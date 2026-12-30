//! One download: a leader thread that looks at the file, makes the pieces and keeps the books, and a worker thread per connection that
//! fetches a piece and writes it in its place. A worker that has finished its piece takes half of the biggest piece left.

use std::fs::{File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::net::{self, Fail};
use crate::pieces::{self, Piece, Saved};
use crate::{DEFAULT_CONNECTIONS, PART_EXT, PATIENCE, Request, names};

/// Where a download is.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// Looking at the file (its size, its name).
    Starting,
    Running,
    Paused,
    Done(PathBuf),
    Failed(String),
    Cancelled,
}

/// A look at a download.
#[derive(Clone, Debug)]
pub struct Status {
    pub phase: Phase,
    /// The file's name, once known.
    pub name: Option<String>,
    pub total: Option<u64>,
    pub done: u64,
    /// Bytes a second, over the last seconds.
    pub speed: u64,
    pub connections: usize,
    /// Nothing comes and it is waited for: the network or the server is away.
    pub waiting: bool,
    /// Whether a pause keeps what was fetched (the server answers ranges and said the size).
    pub resumable: bool,
    /// The file's pieces in order, each with what is written of it and whether a connection is on it now: what a progress bar draws
    /// the connections' work from. One piece from 0 for a download without ranges.
    pub segments: Vec<Segment>,
}

/// One piece of a download: its bytes `start..end`, how many of them are written from `start`, and whether a connection works on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub start: u64,
    pub end: u64,
    pub done: u64,
    pub active: bool,
}

/// The pieces as [`Status::segments`] gives them, in the file's order.
fn segments_of(b: &Book) -> Vec<Segment> {
    if b.pieces.is_empty() {
        let end = b.total.unwrap_or(b.streamed).max(b.streamed);
        return if end == 0 { Vec::new() } else { vec![Segment { start: 0, end, done: b.streamed, active: b.phase == Phase::Running }] };
    }
    let mut out: Vec<Segment> = b
        .pieces
        .iter()
        .enumerate()
        .map(|(i, p)| Segment { start: p.start, end: p.end, done: p.done.min(p.end - p.start), active: b.busy.get(i).copied().unwrap_or(false) })
        .collect();
    out.sort_by_key(|s| s.start);
    out
}

struct Book {
    phase: Phase,
    url: String,
    name: Option<String>,
    /// The finished file's path, chosen once the name is known.
    target: Option<PathBuf>,
    total: Option<u64>,
    ranges: bool,
    validator: Option<String>,
    pieces: Vec<Piece>,
    busy: Vec<bool>,
    /// The bytes of a download without ranges (one stream).
    streamed: u64,
    workers: usize,
    /// The last error a worker met, how long nothing has come since, and how many answers in a row were not what was asked for.
    last_error: Option<String>,
    barren: Option<Barren>,
    wrong: u32,
    /// The disk took no more: every worker ends.
    stop: bool,
    speed: u64,
}

/// How long nothing has come. Counted from one try to the next and never more than a minute at once: the hours a PC slept through
/// are no time in which the network was asked for.
struct Barren {
    last: Instant,
    sum: Duration,
}

impl Barren {
    fn more(&mut self, now: Instant) {
        self.sum += now.duration_since(self.last).min(Duration::from_secs(60));
        self.last = now;
    }
}

struct Shared {
    req: Request,
    book: Mutex<Book>,
    changed: Condvar,
    pause: AtomicBool,
    cancel: AtomicBool,
}

/// A running (or paused, or finished) download. Clones steer the same download.
#[derive(Clone)]
pub struct Download {
    shared: Arc<Shared>,
}

/// After this many answers in a row that were not what was asked for the download fails.
const MAX_WRONG: u32 = 6;
/// How often a download that cannot go on from where it was begins again by itself.
const MAX_ANEW: u32 = 3;
const BUF: usize = 256 * 1024;

impl Download {
    /// Starts a new download.
    pub fn start(req: Request) -> Download {
        let d = Download::new(req);
        d.spawn_leader(None);
        d
    }

    /// Goes on with a download from its `<file>.hdpart.json`: what was fetched is kept when the file on the server is still the same
    /// (its size and its `ETag` or date); else it starts again. `req.url` and `req.dir` may be left empty (the saved ones are used).
    pub fn continue_from(state: &Path, req: Request) -> std::io::Result<Download> {
        let saved = notes(state)?;
        let d = Download::from_notes(req, state, &saved);
        // (what is there is its own, also when it has to begin again)
        d.shared.book.lock().unwrap().target = Some(d.shared.req.dir.join(&saved.name));
        d.spawn_leader(Some(saved));
        Ok(d)
    }

    /// A download from its `<file>.hdpart.json`, paused: it shows what it has and goes on at [`Download::resume`] (a program that
    /// starts again lists its unfinished downloads without fetching anything yet).
    pub fn paused_from(state: &Path, req: Request) -> std::io::Result<Download> {
        let saved = notes(state)?;
        let d = Download::from_notes(req, state, &saved);
        {
            let mut b = d.shared.book.lock().unwrap();
            b.phase = Phase::Paused;
            b.name = Some(saved.name.clone());
            b.target = Some(d.shared.req.dir.join(&saved.name));
            b.total = saved.total;
            b.ranges = true;
            b.validator = saved.validator.clone();
            b.busy = vec![false; saved.pieces.len()];
            b.pieces = saved.pieces;
        }
        Ok(d)
    }

    /// One of which only its request and its file's place are left: it shows how it ended and begins again at [`Download::resume`].
    pub fn ended(req: Request, target: Option<PathBuf>, phase: Phase) -> Download {
        let d = Download::new(req);
        {
            let mut b = d.shared.book.lock().unwrap();
            b.name = target.as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned());
            b.target = target;
            b.phase = phase;
        }
        d
    }

    /// One listed from an earlier run, which had failed then: it says so until it is resumed.
    pub fn failed(&self, why: String) {
        let mut b = self.shared.book.lock().unwrap();
        if matches!(b.phase, Phase::Paused | Phase::Failed(_)) {
            b.phase = Phase::Failed(why);
        }
    }

    /// What it was asked for with.
    pub fn request(&self) -> &Request {
        &self.shared.req
    }

    /// The file it is (or will be) saved as, once known.
    pub fn target(&self) -> Option<PathBuf> {
        self.shared.book.lock().unwrap().target.clone()
    }

    pub fn url(&self) -> String {
        self.shared.book.lock().unwrap().url.clone()
    }

    fn from_notes(mut req: Request, state: &Path, saved: &Saved) -> Download {
        if req.url.is_empty() {
            req.url = saved.url.clone();
        }
        if req.dir.as_os_str().is_empty() {
            req.dir = state.parent().map(Path::to_path_buf).unwrap_or_default();
        }
        let d = Download::new(req);
        // (where the link led the last time; the link itself is asked again when that is over)
        d.shared.book.lock().unwrap().url = saved.url.clone();
        d
    }

    fn new(req: Request) -> Download {
        let url = req.url.clone();
        Download { shared: Arc::new(Shared { req, book: Mutex::new(Book::new(url)), changed: Condvar::new(), pause: AtomicBool::new(false), cancel: AtomicBool::new(false) }) }
    }

    pub fn status(&self) -> Status {
        let b = self.shared.book.lock().unwrap();
        Status {
            phase: b.phase.clone(),
            name: b.name.clone(),
            total: b.total,
            done: b.done(),
            speed: if b.phase == Phase::Running { b.speed } else { 0 },
            connections: b.workers,
            waiting: matches!(b.phase, Phase::Starting | Phase::Running) && b.barren.as_ref().is_some_and(|x| !x.sum.is_zero()),
            resumable: b.ranges && b.total.is_some(),
            segments: segments_of(&b),
        }
    }

    /// Stops the connections; what was fetched stays (when the server answers ranges). [`Download::resume`] goes on.
    pub fn pause(&self) {
        let b = self.shared.book.lock().unwrap();
        if matches!(b.phase, Phase::Running | Phase::Starting) {
            self.shared.pause.store(true, Ordering::SeqCst);
        }
    }

    /// Goes on after a pause, or tries again after a failure.
    pub fn resume(&self) {
        let saved = {
            let mut b = self.shared.book.lock().unwrap();
            if !matches!(b.phase, Phase::Paused | Phase::Failed(_)) {
                return;
            }
            b.phase = Phase::Starting;
            (b.barren, b.wrong, b.stop) = (None, 0, false);
            b.last_error = None;
            b.saved()
        };
        self.shared.pause.store(false, Ordering::SeqCst);
        self.spawn_leader(saved);
    }

    /// Stops it and removes the unfinished file.
    pub fn cancel(&self) {
        self.shared.cancel.store(true, Ordering::SeqCst);
        let mut b = self.shared.book.lock().unwrap();
        // (a paused or failed download has no leader to clean up after it: done here)
        if matches!(b.phase, Phase::Paused | Phase::Failed(_)) {
            if let Some(t) = &b.target {
                remove_part(t);
            }
            b.phase = Phase::Cancelled;
            self.shared.changed.notify_all();
        }
    }

    /// Waits until it is no longer starting or running.
    pub fn wait(&self) -> Status {
        let mut b = self.shared.book.lock().unwrap();
        while matches!(b.phase, Phase::Starting | Phase::Running) {
            b = self.shared.changed.wait(b).unwrap();
        }
        drop(b);
        self.status()
    }

    fn spawn_leader(&self, saved: Option<Saved>) {
        let shared = self.shared.clone();
        thread::spawn(move || {
            let end = lead(&shared, saved);
            let mut b = shared.book.lock().unwrap();
            b.phase = end;
            b.workers = 0;
            shared.changed.notify_all();
        });
    }
}

impl Book {
    fn new(url: String) -> Book {
        Book {
            phase: Phase::Starting,
            url,
            name: None,
            target: None,
            total: None,
            ranges: false,
            validator: None,
            pieces: Vec::new(),
            busy: Vec::new(),
            streamed: 0,
            workers: 0,
            last_error: None,
            barren: None,
            wrong: 0,
            stop: false,
            speed: 0,
        }
    }

    fn done(&self) -> u64 {
        if self.pieces.is_empty() { self.streamed } else { self.pieces.iter().map(|p| p.done).sum() }
    }

    /// A try brought nothing. True when it is time to give up.
    fn failed(&mut self, f: &Fail, patience: Duration) -> bool {
        self.last_error = Some(f.to_string());
        let now = Instant::now();
        self.barren.get_or_insert(Barren { last: now, sum: Duration::ZERO }).more(now);
        let sum = self.barren.as_ref().map_or(Duration::ZERO, |b| b.sum);
        match f {
            Fail::Refused(_) => true,
            Fail::Again(_) => sum >= patience,
            Fail::Busy(_) => sum >= patience / 6,
            Fail::Wrong(_) => {
                self.wrong += 1;
                self.wrong >= MAX_WRONG
            }
        }
    }

    /// Bytes came.
    fn fed(&mut self) {
        (self.barren, self.wrong) = (None, 0);
    }

    /// What lets this download go on later (only one with ranges and a known size).
    fn saved(&self) -> Option<Saved> {
        (self.ranges && self.total.is_some() && !self.pieces.is_empty()).then(|| Saved {
            url: self.url.clone(),
            name: self.name.clone().unwrap_or_default(),
            total: self.total,
            pieces: self.pieces.clone(),
            validator: self.validator.clone(),
        })
    }
}

/// `<target>.hdpart`, the file while it downloads.
pub fn part_of(target: &Path) -> PathBuf {
    let mut s = target.as_os_str().to_owned();
    s.push(".");
    s.push(PART_EXT);
    PathBuf::from(s)
}

/// `<target>.hdpart.json`, what lets it go on later.
pub fn state_of(target: &Path) -> PathBuf {
    let mut s = part_of(target).into_os_string();
    s.push(".json");
    PathBuf::from(s)
}

/// Reads the notes beside an unfinished file; one another program holds for a moment is asked for again.
fn notes(state: &Path) -> std::io::Result<Saved> {
    let mut tries = 0;
    let bytes = loop {
        match std::fs::read(state) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound && tries < 6 => {
                tries += 1;
                thread::sleep(Duration::from_millis(100));
            }
            r => break r?,
        }
    };
    serde_json::from_slice(&bytes).map_err(std::io::Error::other)
}

fn remove_part(target: &Path) {
    let _ = std::fs::remove_file(part_of(target));
    let _ = std::fs::remove_file(state_of(target));
}

fn write_state(target: &Path, saved: &Saved) {
    if let Ok(bytes) = serde_json::to_vec(saved) {
        let mut tmp = state_of(target).into_os_string();
        tmp.push(".tmp");
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, state_of(target));
        }
    }
}

/// Marks the file sparse, or plain again (which Windows does only when it has no holes left). Where it cannot be, nothing changes.
#[cfg(windows)]
pub(crate) fn sparse(f: &File, on: bool) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{FILE_SET_SPARSE_BUFFER, FSCTL_SET_SPARSE};
    let buf = FILE_SET_SPARSE_BUFFER { SetSparse: on };
    let mut got = 0u32;
    // SAFETY: the handle is the open file's; the buffer is a local of the size given, and no output is asked for
    unsafe {
        DeviceIoControl(f.as_raw_handle() as _, FSCTL_SET_SPARSE, (&raw const buf).cast(), size_of::<FILE_SET_SPARSE_BUFFER>() as u32, std::ptr::null_mut(), 0, &mut got, std::ptr::null_mut());
    }
}

#[cfg(not(windows))]
pub(crate) fn sparse(_: &File, _: bool) {}

#[cfg(windows)]
fn write_at(f: &File, mut buf: &[u8], mut at: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let n = f.seek_write(buf, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        buf = &buf[n..];
        at += n as u64;
    }
    Ok(())
}

#[cfg(unix)]
fn write_at(f: &File, buf: &[u8], at: u64) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    f.write_all_at(buf, at)
}

/// The request as sent to `url`: the site's cookies go only to the site they belong to (the browser's final address, tried when
/// the link is refused, may be another one).
fn for_url(req: &Request, url: &str) -> Request {
    let host = |u: &str| u.split_once("://").map(|(_, r)| r.split(['/', '?', '#']).next().unwrap_or("").to_ascii_lowercase()).unwrap_or_default();
    let same = host(url) == host(&req.url);
    Request { url: url.to_string(), cookie: if same { req.cookie.clone() } else { None }, ..req.clone() }
}

fn connections(req: &Request) -> usize {
    if req.connections == 0 { DEFAULT_CONNECTIONS } else { req.connections }
}

/// The leader: everything from the first look to the finished file. Returns how it ended.
fn lead(shared: &Arc<Shared>, mut saved: Option<Saved>) -> Phase {
    let mut anew = 0;
    loop {
        match once(shared, saved.take()) {
            End::Phase(p) => return p,
            End::Lost(e) => {
                anew += 1;
                if anew > MAX_ANEW {
                    return Phase::Failed(e);
                }
                shared.book.lock().unwrap().phase = Phase::Starting;
                if rest(shared, anew) {
                    let target = shared.book.lock().unwrap().target.clone();
                    return stop_phase(shared, target.as_deref());
                }
            }
        }
    }
}

/// How one run at the file ended.
enum End {
    Phase(Phase),
    /// The connection was lost, and nothing can be kept: from the beginning again.
    Lost(String),
}

impl From<Phase> for End {
    fn from(p: Phase) -> End {
        End::Phase(p)
    }
}

fn patience(req: &Request) -> Duration {
    if req.patience.is_zero() { PATIENCE } else { req.patience }
}

fn once(shared: &Arc<Shared>, saved: Option<Saved>) -> End {
    let agent = net::agent();
    let req = &shared.req;
    let stopped = || shared.cancel.load(Ordering::SeqCst) || shared.pause.load(Ordering::SeqCst);

    // ---- the first look
    // (an address a link led to is good for a while only: then the link itself, then where the browser had got to)
    let mut others: Vec<String> = req.fallback_url.iter().cloned().collect();
    if shared.book.lock().unwrap().url != req.url {
        others.push(req.url.clone());
    }
    let mut tries = 0;
    let probe = loop {
        let url = shared.book.lock().unwrap().url.clone();
        match net::probe(&agent, &for_url(req, &url)) {
            Ok(p) => break p,
            // refused: once more from the address the browser's own download had reached (a link only a browser may follow, or
            // one it has used up), without the cookies when that is another site
            Err(Fail::Refused(_)) if !others.is_empty() => {
                shared.book.lock().unwrap().url = others.pop().unwrap_or_default();
                continue;
            }
            Err(f) => {
                tries += 1;
                if shared.book.lock().unwrap().failed(&f, patience(req)) {
                    return Phase::Failed(f.to_string()).into();
                }
                if rest(shared, tries) {
                    let target = shared.book.lock().unwrap().target.clone();
                    return stop_phase(shared, target.as_deref()).into();
                }
            }
        }
    };

    // ---- the name, the file, the pieces
    let same = saved.as_ref().is_some_and(|s| probe.ranges && s.total == probe.total && (s.validator.is_none() || s.validator == probe.validator));
    // The server did ranges before and does not now: that is another page (a sign-in that ran out, a "try again later"), not the
    // file. What was fetched stays.
    if !probe.ranges && saved.as_ref().is_some_and(|s| s.done() > 0) {
        return Phase::Failed("the server does not give this file any more: open its page and start the download there again".into()).into();
    }
    let name = match (&saved, &req.name) {
        (Some(s), _) if same && !s.name.is_empty() => s.name.clone(),
        (_, Some(n)) => names::safe(n),
        _ => names::safe(probe.name.as_deref().unwrap_or("download")),
    };
    let own = shared.book.lock().unwrap().target.clone();
    let dir = match (&own, req.folder.and_then(|f| f(&name))) {
        // it goes on where it is
        (Some(t), _) if same => t.parent().unwrap_or(&req.dir).to_path_buf(),
        (_, Some(own)) if !same => {
            let own = req.dir.join(names::safe(&own));
            if std::fs::create_dir_all(&own).is_ok() { own } else { req.dir.clone() }
        }
        _ => req.dir.clone(),
    };
    // (one that begins again takes the place it had: what lies there unfinished is its own)
    let target = match own {
        _ if same => dir.join(&name),
        Some(t) if !t.exists() && t.parent().is_some_and(Path::is_dir) => {
            remove_part(&t);
            t
        }
        own => {
            if let Some(t) = &own {
                remove_part(t);
            }
            names::free_path(&dir, &name, |p| p.exists() || part_of(p).exists())
        }
    };
    let file = match OpenOptions::new().create(true).write(true).truncate(!same).open(part_of(&target)) {
        Ok(f) => Arc::new(f),
        Err(e) => return Phase::Failed(format!("{}: {e}", part_of(&target).display())).into(),
    };
    if let Some(total) = probe.total.filter(|_| probe.ranges) {
        // (the whole size at once: the pieces are written where they belong). Sparse first: NTFS fills a plain file with zeros up
        // to every write that lands past what was written, so a connection far into the file waited for gigabytes of zeros to be
        // written (and the disk wrote everything twice). A sparse file has no such fill; it is made plain again when it is done.
        sparse(&file, true);
        let _ = file.set_len(total);
    }
    let pieces = match (&saved, probe.total) {
        (Some(s), _) if same => s.pieces.clone(),
        (_, Some(total)) if probe.ranges => pieces::plan(total, connections(req)),
        _ => Vec::new(),
    };
    {
        let mut b = shared.book.lock().unwrap();
        b.url = probe.url.clone();
        b.name = target.file_name().map(|n| n.to_string_lossy().into_owned());
        b.target = Some(target.clone());
        b.total = probe.total;
        b.ranges = probe.ranges;
        b.validator = probe.validator.clone();
        b.busy = vec![false; pieces.len()];
        b.pieces = pieces;
        b.streamed = 0;
        b.fed();
        b.phase = Phase::Running;
        shared.changed.notify_all();
    }

    // ---- no ranges: the first answer is the download, in one stream
    if !probe.ranges {
        let Some(mut body) = probe.body else { return Phase::Failed("the server sent no file".into()).into() };
        shared.book.lock().unwrap().workers = 1;
        let mut buf = vec![0u8; BUF];
        let mut at = 0u64;
        let mut meter = Meter::new();
        loop {
            if stopped() {
                // (nothing can be kept without ranges: a resume starts it again)
                drop(file);
                remove_part(&target);
                return stop_phase(shared, Some(&target)).into();
            }
            match body.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    crate::pace::take(n, &stopped);
                    if let Err(e) = write_at(&file, &buf[..n], at) {
                        return Phase::Failed(e.to_string()).into();
                    }
                    at += n as u64;
                    let mut b = shared.book.lock().unwrap();
                    b.streamed = at;
                    b.speed = meter.add(at);
                }
                Err(e) => {
                    drop(file);
                    remove_part(&target);
                    return End::Lost(format!("the connection was lost, and this server cannot go on from where it was: {e}"));
                }
            }
        }
        if probe.total.is_some_and(|t| t != at) {
            drop(file);
            remove_part(&target);
            return End::Lost("the file arrived shorter than the server said".into());
        }
        return finish(shared, file, &target).into();
    }
    drop(probe.body);

    // ---- ranges: the workers
    // With no count asked for, a few connections first, then half as many again while the added ones still make it faster (`Grower`); a
    // count the caller asked for is used as it is.
    let count = shared.book.lock().unwrap().pieces.len();
    let mut grower = (req.connections == 0).then(Grower::new);
    let first = if grower.is_some() { START_CONNECTIONS } else { connections(req) };
    let mut handles = Vec::new();
    for _ in 0..first.min(count.max(1)) {
        let (shared, file, agent) = (shared.clone(), file.clone(), agent.clone());
        handles.push(thread::spawn(move || work(&shared, &file, &agent)));
    }
    shared.book.lock().unwrap().workers = handles.len();
    // the books: the speed, the state on the disk now and then
    let mut meter = Meter::new();
    let mut saved_at = Instant::now();
    loop {
        let (finished, done, saved, workers, left) = {
            let b = shared.book.lock().unwrap();
            let (mut b, _) = shared.changed.wait_timeout(b, Duration::from_millis(250)).unwrap();
            let done = b.done();
            b.speed = meter.add(done);
            let left = b.total.map_or(0, |t| t.saturating_sub(done));
            (b.workers == 0 || b.pieces.iter().all(Piece::finished), done, b.saved(), b.workers, left)
        };
        if let Some(g) = grower.as_mut()
            && !finished
            && !stopped()
        {
            for _ in 0..g.more(Instant::now(), done, workers, left) {
                let (sh, file, agent) = (shared.clone(), file.clone(), agent.clone());
                shared.book.lock().unwrap().workers += 1;
                handles.push(thread::spawn(move || work(&sh, &file, &agent)));
            }
        }
        if saved_at.elapsed() >= Duration::from_secs(2) {
            if let Some(s) = saved {
                write_state(&target, &s);
            }
            saved_at = Instant::now();
        }
        if finished {
            break;
        }
    }
    for h in handles {
        let _ = h.join();
    }
    let (finished, error, saved) = {
        let b = shared.book.lock().unwrap();
        (b.pieces.iter().all(Piece::finished), b.last_error.clone(), b.saved())
    };
    if finished {
        return finish(shared, file, &target).into();
    }
    if let Some(s) = &saved {
        write_state(&target, s);
    }
    drop(file);
    if stopped() {
        return stop_phase(shared, Some(&target)).into();
    }
    Phase::Failed(error.unwrap_or_else(|| "the download stopped".into())).into()
}

/// Paused, or cancelled (a cancel removes the unfinished file).
fn stop_phase(shared: &Shared, target: Option<&Path>) -> Phase {
    if shared.cancel.load(Ordering::SeqCst) {
        if let Some(t) = target {
            remove_part(t);
        }
        Phase::Cancelled
    } else {
        Phase::Paused
    }
}

/// Waits before try `tries` (1, 2, 4, 8 s); true when a pause or a cancel came meanwhile.
fn rest(shared: &Shared, tries: u32) -> bool {
    let until = Instant::now() + Duration::from_secs(1 << tries.clamp(1, 4).saturating_sub(1));
    while Instant::now() < until {
        if shared.cancel.load(Ordering::SeqCst) || shared.pause.load(Ordering::SeqCst) {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

/// The finished file gets its name (a free one, if the name was taken meanwhile); the state beside it goes.
fn finish(shared: &Shared, file: Arc<File>, target: &Path) -> Phase {
    let _ = file.sync_all();
    // every byte is written: nothing of it is a hole any more, and the file is an ordinary one again
    sparse(&file, false);
    drop(file);
    // the checksum the caller knows: a file that is not it is not given its name
    if let Some(want) = &shared.req.sha256 {
        match crate::check::sha256_of(&part_of(target)) {
            Ok(got) if got.eq_ignore_ascii_case(want.trim()) => {}
            Ok(got) => {
                remove_part(target);
                return Phase::Failed(format!("the file arrived different from the expected one (SHA-256 {got}, expected {want})"));
            }
            Err(e) => return Phase::Failed(e.to_string()),
        }
    }
    let to = if target.exists() {
        let name = target.file_name().unwrap_or_default().to_string_lossy().into_owned();
        names::free_path(target.parent().unwrap_or(Path::new("")), &name, |p| p.exists())
    } else {
        target.to_path_buf()
    };
    match std::fs::rename(part_of(target), &to) {
        Ok(()) => {
            let _ = std::fs::remove_file(state_of(target));
            // marked as coming from the internet, as browsers mark their downloads (Defender and SmartScreen look at it)
            crate::check::mark_of_the_web(&to, &shared.req.url, shared.req.referer.as_deref());
            let mut b = shared.book.lock().unwrap();
            b.name = to.file_name().map(|n| n.to_string_lossy().into_owned());
            b.target = Some(to.clone());
            Phase::Done(to)
        }
        Err(e) => Phase::Failed(format!("{}: {e}", to.display())),
    }
}

/// A worker: takes a piece (a free one, else half of the biggest), fetches it, until nothing is left or it is told to stop.
fn work(shared: &Arc<Shared>, file: &File, agent: &ureq::Agent) {
    let stopped = || shared.cancel.load(Ordering::SeqCst) || shared.pause.load(Ordering::SeqCst);
    let mut buf = vec![0u8; BUF];
    let mut tries = 0;
    'pieces: loop {
        if stopped() {
            break;
        }
        // ---- a piece
        let (ix, url, validator, from, to) = {
            let mut b = shared.book.lock().unwrap();
            if b.stop {
                break;
            }
            let free = (0..b.pieces.len()).find(|&i| !b.busy[i] && !b.pieces[i].finished());
            let ix = match free {
                Some(i) => i,
                None => match pieces::split_biggest(&mut b.pieces) {
                    Some(i) => {
                        b.busy.push(false);
                        i
                    }
                    None => break,
                },
            };
            b.busy[ix] = true;
            (ix, b.url.clone(), b.validator.clone(), b.pieces[ix].next(), b.pieces[ix].end)
        };
        let release = || {
            let mut b = shared.book.lock().unwrap();
            b.busy[ix] = false;
            shared.changed.notify_all();
        };
        // ---- its bytes
        let mut body = match net::fetch(agent, &url, &for_url(&shared.req, &url), from, to, validator.as_deref()) {
            Ok(r) => r,
            Err(f) => {
                // (one connection that is refused leaves its piece to the others: some servers only take so many)
                let enough = shared.book.lock().unwrap().failed(&f, patience(&shared.req));
                release();
                tries += 1;
                if enough || rest(shared, tries) {
                    break;
                }
                continue;
            }
        };
        let mut came = false;
        loop {
            if stopped() {
                release();
                break 'pieces;
            }
            // (the piece may have been shortened by a worker that took half of it)
            let (at, end) = {
                let b = shared.book.lock().unwrap();
                (b.pieces[ix].next(), b.pieces[ix].end)
            };
            if at >= end {
                break;
            }
            let room = usize::try_from(end - at).unwrap_or(usize::MAX).min(buf.len());
            // a socket gives a few KB a read: they are gathered into one write of up to BUF, not one write each
            let (n, ended, failed) = fill(&mut body, &mut buf[..room], &stopped);
            let lost = || Fail::Again(failed.as_ref().map_or_else(|| "the connection was lost".into(), ToString::to_string));
            match n {
                // the server ended early (or failed): the rest is asked for again
                0 => {
                    if stopped() || came {
                        break;
                    }
                    let enough = shared.book.lock().unwrap().failed(&lost(), patience(&shared.req));
                    release();
                    tries += 1;
                    if enough || rest(shared, tries) {
                        break 'pieces;
                    }
                    continue 'pieces;
                }
                n => {
                    if let Err(e) = write_at(file, &buf[..n], at) {
                        let mut b = shared.book.lock().unwrap();
                        b.last_error = Some(e.to_string());
                        b.stop = true;
                        b.busy[ix] = false;
                        shared.changed.notify_all();
                        break 'pieces;
                    }
                    let mut b = shared.book.lock().unwrap();
                    let p = &mut b.pieces[ix];
                    // (the end may have moved while writing: count only up to it)
                    p.done += (n as u64).min(p.end.saturating_sub(p.next()));
                    b.fed();
                    (came, tries) = (true, 0);
                    if ended || failed.is_some() {
                        break;
                    }
                }
            }
        }
        release();
    }
    let mut b = shared.book.lock().unwrap();
    b.workers = b.workers.saturating_sub(1);
    shared.changed.notify_all();
}

/// Reads into `buf` until it is full, the body ends, a read fails, half a second is over (a slow line's bytes are shown and kept as
/// they come) or the download is told to stop: (bytes read, ended, the failure).
fn fill(body: &mut impl Read, buf: &mut [u8], stopped: &impl Fn() -> bool) -> (usize, bool, Option<std::io::Error>) {
    let mut n = 0;
    let began = Instant::now();
    while n < buf.len() {
        match body.read(&mut buf[n..]) {
            Ok(0) => return (n, true, None),
            Ok(k) => {
                crate::pace::take(k, stopped);
                n += k;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return (n, false, Some(e)),
        }
        if stopped() || began.elapsed() >= Duration::from_millis(500) {
            break;
        }
    }
    (n, false, None)
}

/// Bytes a second over the last few seconds.
/// Connections a download starts with when the caller asked for no count, and the most it grows to.
const START_CONNECTIONS: usize = 8;
const MOST_CONNECTIONS: usize = 32;
/// How long a connection count is given before the speed is compared, and the part of what the added ones could bring at best that
/// makes more of them worth it (half as many again bring at most half the speed again).
const GROW_EVERY: Duration = Duration::from_millis(1500);
const GROW_GAIN: f64 = 0.4;
/// An added connection gets at least this much of what is left.
const GROW_LEFT_EACH: u64 = 2 * 1024 * 1024;

/// More connections while the added ones still made the download faster: a server or a line that is the limit gets no more of them
/// than help (two rounds in a row that brought too little end the growing). Pure, given the times.
struct Grower {
    /// When it last looked, and what had come by then.
    since: Option<(Instant, u64)>,
    /// The speed and the connections before the last ones were added.
    before: Option<(f64, usize)>,
    misses: u8,
}

impl Grower {
    fn new() -> Grower {
        Grower { since: None, before: None, misses: 0 }
    }

    /// How many to add now, with `done` bytes there and `left` to come.
    fn more(&mut self, now: Instant, done: u64, workers: usize, left: u64) -> usize {
        let Some((since, had)) = self.since else {
            // (the first look: the clock starts with the first workers)
            self.since = Some((now, done));
            return 0;
        };
        let took = now.duration_since(since);
        if self.misses >= 2 || took < GROW_EVERY || done <= had {
            return 0;
        }
        self.since = Some((now, done));
        let speed = (done - had) as f64 / took.as_secs_f64();
        if let Some((was, with)) = self.before {
            let best = workers as f64 / with as f64 - 1.0;
            self.misses = if speed < was * (1.0 + best * GROW_GAIN) { self.misses + 1 } else { 0 };
            if self.misses >= 2 {
                return 0;
            }
        }
        let room = MOST_CONNECTIONS.min((left / GROW_LEFT_EACH) as usize).saturating_sub(workers);
        let n = (workers / 2).max(1).min(room);
        if n > 0 {
            self.before = Some((speed, workers));
        }
        n
    }
}

struct Meter {
    samples: std::collections::VecDeque<(Instant, u64)>,
}

impl Meter {
    fn new() -> Meter {
        Meter { samples: std::collections::VecDeque::new() }
    }

    fn add(&mut self, total: u64) -> u64 {
        let now = Instant::now();
        self.samples.push_back((now, total));
        while self.samples.len() > 2 && now.duration_since(self.samples[0].0) > Duration::from_secs(4) {
            self.samples.pop_front();
        }
        let (t0, b0) = self.samples[0];
        let secs = now.duration_since(t0).as_secs_f64();
        if secs < 0.2 { 0 } else { (total.saturating_sub(b0) as f64 / secs) as u64 }
    }
}

#[cfg(test)]
mod write_tests {
    use super::*;

    /// A reader that gives a few bytes a read, as a socket does, and may fail after some.
    struct Trickle(Vec<u8>, usize, Option<usize>);
    impl Read for Trickle {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            if self.2.is_some_and(|f| self.1 >= f) {
                return Err(std::io::Error::other("reset"));
            }
            let k = b.len().min(7).min(self.0.len() - self.1);
            b[..k].copy_from_slice(&self.0[self.1..self.1 + k]);
            self.1 += k;
            Ok(k)
        }
    }

    #[test]
    fn small_reads_are_gathered_into_one_write() {
        let data: Vec<u8> = (0..100u8).collect();
        let mut buf = [0u8; 64];
        let (n, ended, e) = fill(&mut Trickle(data.clone(), 0, None), &mut buf, &|| false);
        assert_eq!((n, ended, e.is_none()), (64, false, true), "filled, not after the first 7 bytes");
        assert_eq!(&buf[..], &data[..64]);
        let (n, ended, _) = fill(&mut Trickle(data[..20].to_vec(), 0, None), &mut buf, &|| false);
        assert_eq!((n, ended), (20, true), "a body that ends gives what it had");
        // a failure keeps the bytes that came before it: they are written, the rest is asked for again
        let (n, _, e) = fill(&mut Trickle(data.clone(), 0, Some(21)), &mut buf, &|| false);
        assert_eq!(n, 21);
        assert!(e.is_some());
        // told to stop, it stops after the read it is in
        let (n, _, _) = fill(&mut Trickle(data, 0, None), &mut buf, &|| true);
        assert_eq!(n, 7);
    }

    #[cfg(windows)]
    #[test]
    fn the_file_is_sparse_while_it_downloads_and_plain_when_done() {
        use std::os::windows::fs::MetadataExt;
        const SPARSE: u32 = 0x200;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.part");
        let f = OpenOptions::new().create(true).write(true).open(&p).unwrap();
        sparse(&f, true);
        f.set_len(512 << 20).unwrap();
        assert_ne!(std::fs::metadata(&p).unwrap().file_attributes() & SPARSE, 0);
        // a write at the far end does not make Windows write the 512 MB before it
        write_at(&f, &[7u8; 4096], (512 << 20) - 4096).unwrap();
        assert!(dir.path().metadata().is_ok());
        // done: every byte written, plain again
        for at in (0..(512u64 << 20) - 4096).step_by(1 << 20) {
            write_at(&f, &[1u8; 1 << 20], at).unwrap();
        }
        sparse(&f, false);
        assert_eq!(std::fs::metadata(&p).unwrap().file_attributes() & SPARSE, 0);
    }
}

#[cfg(test)]
mod grow_tests {
    use super::*;

    const MB: u64 = 1024 * 1024;

    #[test]
    fn connections_are_added_while_they_make_it_faster() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut g = Grower::new();
        assert_eq!(g.more(at(0), 0, 8, 500 * MB), 0, "the first look only starts the clock");
        assert_eq!(g.more(at(1), 10 * MB, 8, 500 * MB), 0, "too soon");
        assert_eq!(g.more(at(2), 20 * MB, 8, 500 * MB), 4, "half as many again");
        assert_eq!(g.more(at(4), 48 * MB, 12, 500 * MB), 6, "10 to 14 MB/s: they helped");
        assert_eq!(g.more(at(6), 76 * MB, 18, 500 * MB), 9, "one miss is not the end");
        assert_eq!(g.more(at(8), 104 * MB, 27, 500 * MB), 0, "two in a row: the line is the limit");
        assert_eq!(g.more(at(20), 900 * MB, 27, 500 * MB), 0, "and it stays so");
    }

    #[test]
    fn no_more_than_the_most_nor_for_little_left() {
        let t0 = Instant::now();
        let after = |workers, left| {
            let mut g = Grower::new();
            g.more(t0, 0, workers, left);
            g.more(t0 + Duration::from_secs(2), 20 * MB, workers, left)
        };
        assert_eq!(after(MOST_CONNECTIONS, 500 * MB), 0);
        assert_eq!(after(MOST_CONNECTIONS - 3, 500 * MB), 3);
        assert_eq!(after(8, 10 * MB), 0, "10 MB left is no work for nine");
        assert_eq!(after(8, 20 * MB), 2);
    }
}
