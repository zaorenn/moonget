//! When downloads run and what happens when the last one is done: the hours they may run in, sleep or shutdown afterwards, and the
//! folder a file goes into by its kind. Set in FoolMoon's Settings (sheet.rs).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mg_engine::Phase;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::hub::{self, Hub, Named, gid_text};

/// What is done when every download has ended. It counts once, then it is `Nothing` again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum After {
    #[default]
    Nothing,
    Sleep,
    Off,
}

/// What is set, as `settings.json` keeps it (beside the speed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub speed: u64,
    /// The hour downloads begin at; none: at any time.
    pub from: Option<u8>,
    pub until: u8,
    pub after: After,
    /// Files that go into the Downloads folder are put into one for their kind.
    pub sort: bool,
    /// The router is asked to let other peers in (torrents); counts from the next start.
    pub router: bool,
}

/// How long before the PC is shut down: Windows says so meanwhile, and it can be called off.
const NOTICE: u32 = 60;
/// How often it looks: while something is on its way, and while nothing is.
const LOOK: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(4)];

/// Whether downloads run at this hour. The hours may go over midnight; the same hour twice is the whole day. Pure.
fn open(k: &Kept, hour: u8) -> bool {
    match k.from {
        None => true,
        Some(f) if f == k.until => true,
        Some(f) if f < k.until => (f..k.until).contains(&hour),
        Some(f) => hour >= f || hour < k.until,
    }
}

/// A download as the plan sees it.
#[derive(Clone, Debug, PartialEq)]
struct Job {
    id: String,
    running: bool,
    /// Whether what was fetched outlives a pause. One that would begin again from nothing is left to finish.
    keeps: bool,
}

/// Which downloads wait for their hour, and which run outside it because the user said so.
#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Waiting {
    held: BTreeSet<String>,
    free: BTreeSet<String>,
}

#[derive(Debug, PartialEq)]
enum Do {
    Hold(String),
    Go(String),
}

impl Waiting {
    fn look(&mut self, open: bool, jobs: &[Job]) -> Vec<Do> {
        let there = |id: &String| jobs.iter().any(|j| &j.id == id);
        self.held.retain(there);
        self.free.retain(there);
        if open {
            self.free.clear();
            return std::mem::take(&mut self.held).into_iter().map(Do::Go).collect();
        }
        let mut out = Vec::new();
        for j in jobs.iter().filter(|j| j.running) {
            // one that waits and runs all the same was started by hand
            if self.held.remove(&j.id) {
                self.free.insert(j.id.clone());
            } else if j.keeps && !self.free.contains(&j.id) {
                self.held.insert(j.id.clone());
                out.push(Do::Hold(j.id.clone()));
            }
        }
        out
    }
}

/// When the last download has ended. It has to have seen one run, and two looks in a row with none: between a link and its file
/// there may be a moment without either.
#[derive(Debug, Default)]
struct End {
    ran: bool,
    quiet: u8,
}
impl End {
    fn look(&mut self, busy: bool) -> bool {
        if busy {
            (self.ran, self.quiet) = (true, 0);
            return false;
        }
        self.quiet = self.quiet.saturating_add(1);
        self.ran && self.quiet == 2 && {
            self.ran = false;
            true
        }
    }
}

#[derive(Default)]
struct State {
    kept: Kept,
    waiting: Waiting,
    end: End,
    /// Windows was told to shut down; it can still be called off.
    leaving: bool,
}

#[derive(Default)]
pub struct Plan(Mutex<State>, tokio::sync::Notify);

impl Plan {
    pub fn open(data: &Path) -> Plan {
        let waiting = read(&waiting_file(data)).unwrap_or_default();
        Plan(Mutex::new(State { kept: kept_in(data), waiting, ..State::default() }), Default::default())
    }
    fn at(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn kept(&self) -> Kept {
        self.at().kept
    }
    /// Changes what is set, and writes it.
    pub fn set(&self, data: &Path, f: impl FnOnce(&mut Kept)) {
        let mut s = self.at();
        let was = s.kept;
        f(&mut s.kept);
        if s.kept == was {
            return;
        }
        if was.after != s.kept.after {
            if std::mem::take(&mut s.leaving) {
                pc::call_off();
            }
            // only what runs from here on counts: chosen while nothing runs, it waits for the next downloads
            s.end = End::default();
        }
        write_kept(data, s.kept);
    }
    /// A download was added: looked at soon, and counted even when it is over before the next look.
    pub fn began(&self) {
        let mut s = self.at();
        s.end = End { ran: s.kept.after != After::Nothing, quiet: 0 };
        drop(s);
        self.1.notify_one();
    }
    /// The user paused it: it does not go on by itself when its hour comes.
    pub fn paused(&self, id: &str) {
        self.at().waiting.held.remove(id);
    }
}

fn read<T: serde::de::DeserializeOwned>(f: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(f).ok()?).ok()
}
fn kept_file(data: &Path) -> PathBuf {
    data.join("settings.json")
}
fn waiting_file(data: &Path) -> PathBuf {
    data.join("waiting.json")
}
fn write_kept(data: &Path, k: Kept) {
    let _ = foolmoon_core::shared::write(&kept_file(data), &serde_json::to_vec_pretty(&k).unwrap_or_default());
}
/// What is set, with nothing in it that no clock has.
pub fn kept_in(data: &Path) -> Kept {
    let mut k: Kept = read(&kept_file(data)).unwrap_or_default();
    k.from = k.from.filter(|h| *h < 24);
    k.until %= 24;
    k
}

/// Something is on its way: a download that runs or waits for its hour, not one the user paused and not a torrent that only seeds.
fn on_its_way(v: &Value, held: bool) -> bool {
    match v["status"].as_str() {
        Some("active") => v["hdSeeding"] != true,
        Some("waiting") => v["hdChoice"] != true,
        Some("paused") => held,
        _ => false,
    }
}

/// How the plan calls a download of the list: a torrent by its hash, which it has also after MoonGet starts again.
fn id_of(v: &Value) -> Option<String> {
    v["infoHash"].as_str().or(v["gid"].as_str()).map(str::to_string)
}
/// The same for a GID.
pub fn id(hub: &Hub, gid: u64) -> String {
    let torrent = match hub::named(gid) {
        Named::Torrent(id) => Some(id),
        Named::Adding(key) => hub.torrent.resolved(key),
        _ => None,
    };
    torrent.and_then(|t| hub.torrent.view(t, false)).map_or_else(|| gid_text(gid), |t| t.info_hash)
}

fn jobs(hub: &Hub) -> Vec<Job> {
    let http = hub.http_jobs().into_iter().map(|(gid, d, _)| {
        let s = d.status();
        Job { id: gid_text(gid), running: s.phase == Phase::Running, keeps: s.resumable }
    });
    let torrents = hub.torrent.list().into_iter().map(|t| Job { running: t.state == "live" && !t.finished, id: t.info_hash, keeps: true });
    http.chain(torrents).collect()
}

async fn steer(hub: &Hub, d: &Do) {
    let (id, go) = match d {
        Do::Go(id) => (id, true),
        Do::Hold(id) => (id, false),
    };
    if let Some(t) = hub.torrent.list().into_iter().find(|t| &t.info_hash == id) {
        let r = if go { hub.torrent.start_torrent(t.id).await } else { hub.torrent.pause_torrent(t.id).await };
        if let Err(e) = r {
            eprintln!("{id}: {e}");
        }
    } else if let Some(d) = hub::gid_of(id).and_then(|g| hub.http(g)) {
        if go { d.resume() } else { d.pause() }
    }
}

/// One look at the downloads and the clock. What the PC is asked for when the last one has ended, if anything.
async fn look(hub: &Hub, hour: u8) -> (After, bool) {
    let jobs = jobs(hub);
    let todo = {
        let mut s = hub.plan.at();
        let was = serde_json::to_vec(&s.waiting).ok();
        let now = open(&s.kept, hour);
        let todo = s.waiting.look(now, &jobs);
        let is = serde_json::to_vec(&s.waiting).ok();
        if is != was {
            let _ = foolmoon_core::shared::write(&waiting_file(&hub.data), &is.unwrap_or_default());
        }
        todo
    };
    for d in &todo {
        steer(hub, d).await;
    }
    if !todo.is_empty() {
        hub.save();
    }
    let list = crate::rpc::all(hub);
    let mut s = hub.plan.at();
    let busy = list.iter().any(|v| on_its_way(v, id_of(v).is_some_and(|i| s.waiting.held.contains(&i))));
    if busy && std::mem::take(&mut s.leaving) {
        pc::call_off();
        return (After::Nothing, true);
    }
    // (nobody asked: nothing is remembered of what ran before somebody does)
    if s.kept.after == After::Nothing || s.leaving || !s.end.look(busy) {
        return (After::Nothing, busy);
    }
    // written down as done before it happens, or the PC would go off again after the next downloads
    let after = s.kept.after;
    write_kept(&hub.data, Kept { after: After::Nothing, ..s.kept });
    match after {
        // until then Settings goes on showing it, so it can be called off there
        After::Off => s.leaving = true,
        _ => s.kept.after = After::Nothing,
    }
    (after, false)
}

/// Follows the downloads for as long as MoonGet runs. `really`: this is the user's MoonGet, which may put the PC to sleep.
pub fn start(hub: &Arc<Hub>, really: bool) {
    let hub = hub.clone();
    tokio::spawn(async move {
        let mut busy = true;
        loop {
            // (a download just added is looked at once its size is known)
            tokio::select! {
                () = tokio::time::sleep(LOOK[usize::from(!busy)]) => {}
                () = hub.plan.1.notified() => tokio::time::sleep(Duration::from_millis(400)).await,
            }
            let after;
            (after, busy) = look(&hub, pc::hour()).await;
            if after == After::Nothing {
                continue;
            }
            if !really {
                eprintln!("the downloads are done: {after:?}");
                continue;
            }
            hub.save();
            crate::sheet::show(&hub);
            match after {
                After::Off => pc::off(),
                After::Sleep => {
                    // (blocks until the PC wakes)
                    let _ = tokio::task::spawn_blocking(pc::sleep).await;
                }
                After::Nothing => {}
            }
        }
    });
}

/// The folder for a file of this kind, by its extension; none for what is no kind of its own. Pure.
fn kind(name: &str, tr: bool) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    let (en, turkish) = match ext.as_str() {
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "flv" | "m4v" | "mpg" | "mpeg" | "ts" | "3gp" => ("Videos", "Videolar"),
        "mp3" | "flac" | "wav" | "m4a" | "aac" | "ogg" | "opus" | "wma" | "aiff" => ("Music", "Müzik"),
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "avif" | "heic" | "bmp" | "tif" | "tiff" | "svg" | "psd" | "ico" => ("Pictures", "Resimler"),
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "rtf" | "txt" | "csv" | "epub" | "mobi" | "md" => ("Documents", "Belgeler"),
        "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "bz2" | "zst" | "tgz" | "cab" => ("Archives", "Arşivler"),
        "exe" | "msi" | "msix" | "msixbundle" | "appx" | "appinstaller" | "iso" | "img" | "apk" | "dmg" | "deb" | "rpm" | "appimage" => ("Programs", "Programlar"),
        _ => return None,
    };
    Some(if tr { turkish } else { en })
}
/// What a [`mg_engine::Request`] asks for the file's own folder.
pub fn folder_of(name: &str) -> Option<String> {
    kind(name, foolmoon_core::system::turkish()).map(str::to_string)
}

mod pc {
    use windows_sys::Win32::System::Power::SetSuspendState;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;

    pub fn hour() -> u8 {
        let mut t = unsafe { std::mem::zeroed() };
        // SAFETY: it fills the SYSTEMTIME it is given
        unsafe { GetLocalTime(&mut t) };
        t.wHour as u8
    }

    fn shutdown(args: &[&str]) {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // by its full path: not whatever is called so in the folder MoonGet runs in
        let exe = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into()).join(r"System32\shutdown.exe");
        if let Err(e) = std::process::Command::new(exe).args(args).creation_flags(CREATE_NO_WINDOW).status() {
            eprintln!("shutdown: {e}");
        }
    }
    /// Windows says it a minute before, and no program is made to close: one with unsaved work can still stop it.
    pub fn off() {
        let say = if foolmoon_core::system::turkish() {
            "İndirmeler bitti, bilgisayar bir dakika içinde kapanacak. Vazgeçmek için FoolMoon Ayarları'nda MoonGet'in \"Bitince\" seçeneğini \"Bir şey yapma\" yap."
        } else {
            "The downloads are done, the PC shuts down in a minute. To keep it on, set \"When all is done\" to \"Do nothing\" in FoolMoon's Settings, MoonGet."
        };
        shutdown(&["/s", "/t", &super::NOTICE.to_string(), "/c", say]);
    }
    pub fn call_off() {
        shutdown(&["/a"]);
    }
    pub fn sleep() {
        // SAFETY: no pointers; false: sleep, not hibernate
        unsafe { SetSuspendState(false, false, false) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hours(from: Option<u8>, until: u8) -> Kept {
        Kept { from, until, ..Kept::default() }
    }
    fn job(id: &str, running: bool, keeps: bool) -> Job {
        Job { id: id.into(), running, keeps }
    }

    #[test]
    fn the_hours_go_over_midnight() {
        let of = |k: Kept| (0..24).filter(|h| open(&k, *h)).collect::<Vec<u8>>();
        assert_eq!(of(hours(None, 7)).len(), 24);
        assert_eq!(of(hours(Some(5), 5)).len(), 24);
        assert_eq!(of(hours(Some(1), 4)), [1, 2, 3]);
        assert_eq!(of(hours(Some(22), 2)), [0, 1, 22, 23]);
    }

    #[test]
    fn what_waits_goes_on_in_its_hour_and_what_the_user_does_holds() {
        let mut w = Waiting::default();
        let running = [job("a", true, true), job("b", true, false), job("c", false, true)];
        assert_eq!(w.look(false, &running), [Do::Hold("a".into())], "b would begin again, c was paused by the user");
        assert_eq!(w.look(false, &[job("a", false, true), job("b", true, false), job("c", false, true)]), []);
        // started by hand outside the hours: it is left alone until they come round again
        assert_eq!(w.look(false, &running), []);
        assert_eq!(w.look(false, &running), []);
        assert_eq!(w.look(true, &running), []);
        assert_eq!(w.look(false, &running), [Do::Hold("a".into())]);
        assert_eq!(w.look(true, &[job("a", false, true), job("c", false, true)]), [Do::Go("a".into())], "c stays paused");
        // one that is gone is not remembered
        w.look(false, &running);
        w.look(false, &[]);
        assert_eq!(w, Waiting::default());
    }

    #[test]
    fn the_end_comes_once_and_only_after_something_ran() {
        let mut e = End::default();
        assert!(![false, false, false].into_iter().any(|b| e.look(b)), "nothing ran");
        assert_eq!([true, false, true, false, false, false, false].map(|b| e.look(b)), [false, false, false, false, true, false, false]);
        assert_eq!([true, false, false].map(|b| e.look(b)), [false, false, true]);
    }

    #[test]
    fn seeding_and_what_the_user_paused_keep_no_pc_awake() {
        use serde_json::json;
        let way = |v: Value| on_its_way(&v, false);
        assert!(way(json!({"status": "active"})) && way(json!({"status": "waiting", "hdChoice": false})));
        assert!(!way(json!({"status": "active", "hdSeeding": true})) && !way(json!({"status": "paused"})) && !way(json!({"status": "complete"})) && !way(json!({"status": "error"})));
        assert!(!way(json!({"status": "waiting", "hdChoice": true})), "it waits for an answer nobody may give tonight");
        assert!(on_its_way(&json!({"status": "paused"}), true), "it goes on when its hour comes");
    }

    #[test]
    fn a_kind_has_its_folder() {
        assert_eq!([kind("Film.MKV", true), kind("a.tar.gz", false), kind("kur.exe", true), kind("not.pdf", false)], [Some("Videolar"), Some("Archives"), Some("Programlar"), Some("Documents")]);
        assert_eq!([kind("noext", true), kind("x.bin", true), kind(".mp4x", false)], [None; 3]);
    }

    #[test]
    fn what_was_kept_before_is_still_read() {
        let dir = std::env::temp_dir().join(format!("moonget-plan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(kept_file(&dir), r#"{"speed": 1048576}"#).unwrap();
        assert_eq!(kept_in(&dir), Kept { speed: 1 << 20, ..Kept::default() });
        let p = Plan::open(&dir);
        p.set(&dir, |k| (k.from, k.until, k.after, k.sort) = (Some(1), 7, After::Off, true));
        assert_eq!(kept_in(&dir), Kept { speed: 1 << 20, from: Some(1), until: 7, after: After::Off, sort: true, router: false });
        std::fs::write(kept_file(&dir), r#"{"from": 99, "until": 200}"#).unwrap();
        assert_eq!(kept_in(&dir), Kept { until: 8, ..Kept::default() });
        let _ = std::fs::remove_dir_all(&dir);
    }
}
