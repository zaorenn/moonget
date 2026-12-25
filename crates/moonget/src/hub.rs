//! Every download the program holds: the HTTP ones (`mg-engine`) and the torrents (`mg-torrent`, torwatch's engine), each known
//! by a GID as aria2 names them (16 hex digits). The HTTP downloads are listed in `jobs.json` so that a program started again shows
//! the unfinished ones (paused) and the finished ones until they are cleared; the torrents keep their own session.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use mg_engine::{Download, PATIENCE, Phase, Request, state_of};
use mg_torrent::engine::Engine;
use mg_torrent::seeding::Seeding;
use serde::{Deserialize, Serialize};

/// The high bits of a GID say what it names: a torrent by its session id, or a torrent still being added (its metadata coming) by
/// its key. An HTTP download's GID is a plain counter.
pub const TORRENT: u64 = 0x7470 << 48;
pub const ADDING: u64 = 0x6164 << 48;
/// A transfer another app does itself (guest.rs).
pub const GUEST: u64 = 0x6773 << 48;
const KIND: u64 = 0xffff << 48;

pub fn gid_text(gid: u64) -> String {
    format!("{gid:016x}")
}

pub fn gid_of(text: &str) -> Option<u64> {
    u64::from_str_radix(text.trim(), 16).ok()
}

/// What a GID names.
pub enum Named {
    Http(u64),
    Torrent(usize),
    Adding(u64),
    Guest(u64),
}

pub fn named(gid: u64) -> Named {
    match gid & KIND {
        TORRENT => Named::Torrent((gid & !KIND) as usize),
        ADDING => Named::Adding(gid & !KIND),
        GUEST => Named::Guest(gid & !KIND),
        _ => Named::Http(gid),
    }
}

pub struct HttpJob {
    pub gid: u64,
    /// Started in a private window: written down nowhere.
    pub private: bool,
    pub download: Download,
    pub dir: PathBuf,
    /// Its cookies as they are written down (sealed once: each sealing gives other bytes).
    cookie: Option<String>,
}

/// A line of `jobs.json`.
#[derive(Serialize, Deserialize)]
struct Listed {
    gid: u64,
    url: String,
    dir: PathBuf,
    /// The finished file, or the file it will be.
    target: Option<PathBuf>,
    /// "paused", "complete", "error" or "removed"
    status: String,
    #[serde(default)]
    error: Option<String>,
    /// What it was asked for with, for one that is not done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asked: Option<Asked>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Asked {
    /// The address it was asked for under (`Listed::url` is where that led).
    url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    referer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fallback: Option<String>,
    connections: usize,
    /// The site's cookies, sealed (seal.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    cookie: Option<String>,
}

impl Asked {
    fn of(r: &Request, cookie: Option<String>) -> Asked {
        Asked {
            url: r.url.clone(),
            name: r.name.clone(),
            referer: r.referer.clone(),
            user_agent: r.user_agent.clone(),
            sha256: r.sha256.clone(),
            fallback: r.fallback_url.clone(),
            connections: r.connections,
            cookie,
        }
    }
    fn request(self, dir: PathBuf) -> Request {
        Request {
            url: self.url,
            dir,
            name: self.name,
            referer: self.referer,
            cookie: self.cookie.as_deref().and_then(crate::seal::open),
            user_agent: self.user_agent,
            connections: self.connections,
            fallback_url: self.fallback,
            sha256: self.sha256,
            folder: None,
            patience: PATIENCE,
        }
    }
}

pub struct Hub {
    pub token: String,
    pub data: PathBuf,
    /// Where a download goes when nothing else is said.
    pub downloads: PathBuf,
    pub torrent: Arc<Engine>,
    /// What happens to a torrent after it has finished: how long it seeds.
    pub seeding: Arc<Seeding>,
    pub guests: crate::guest::Guests,
    /// When downloads run, and what follows the last one.
    pub plan: crate::plan::Plan,
    http: Mutex<Vec<HttpJob>>,
    /// HTTP downloads that ended in an earlier run (they have no `Download` any more): shown until cleared.
    ended: Mutex<Vec<EndedJob>>,
    next: AtomicU64,
    written: Mutex<Vec<u8>>,
}

/// A finished (or failed) HTTP download from an earlier run.
#[derive(Clone)]
pub struct EndedJob {
    pub gid: u64,
    pub url: String,
    pub dir: PathBuf,
    pub target: Option<PathBuf>,
    pub phase: Phase,
}

impl Hub {
    pub fn new(token: String, data: PathBuf, downloads: PathBuf, torrent: Arc<Engine>) -> Hub {
        let seeding = Seeding::new(torrent.clone(), &data);
        let plan = crate::plan::Plan::open(&data);
        let hub = Hub { plan, token, data, downloads, torrent, seeding, guests: Default::default(), http: Mutex::new(Vec::new()), ended: Mutex::new(Vec::new()), next: AtomicU64::new(1), written: Mutex::default() };
        hub.restore();
        hub
    }

    fn jobs_file(&self) -> PathBuf {
        self.data.join("jobs.json")
    }

    /// The HTTP downloads of the last run: the unfinished ones paused (from their state beside the file), the rest as they ended.
    fn restore(&self) {
        let bytes = match foolmoon_core::shared::slurp(&self.jobs_file()) {
            Ok(Some(b)) => b,
            Ok(None) => return,
            Err(e) => {
                // (it cannot be read now: the next save must not wipe it)
                eprintln!("jobs.json: {e}");
                let _ = std::fs::copy(self.jobs_file(), self.data.join("jobs.json.kept"));
                return;
            }
        };
        let Some(list) = foolmoon_core::shared::parse::<Vec<Listed>>(&bytes) else {
            let _ = std::fs::rename(self.jobs_file(), self.data.join(format!("jobs.json.broken-{}", foolmoon_core::shared::now_ms())));
            return;
        };
        let mut top = 0;
        for mut l in list {
            top = top.max(l.gid);
            // (it may lie in the folder of its kind, not in the one it was asked into)
            if let Some(own) = l.target.as_deref().and_then(Path::parent) {
                l.dir = own.to_path_buf();
            }
            let resumable = l.target.as_deref().map(state_of).filter(|s| s.exists());
            match (l.status.as_str(), resumable) {
                ("complete", _) => self.ended.lock().unwrap().push(EndedJob { gid: l.gid, url: l.url, dir: l.dir, target: l.target.clone(), phase: Phase::Done(l.target.unwrap_or_default()) }),
                ("removed", _) => {}
                (status, state) => {
                    let cookie = l.asked.as_ref().and_then(|a| a.cookie.clone());
                    let req = l.asked.unwrap_or_else(|| Asked { url: l.url.clone(), ..Default::default() }).request(l.dir.clone());
                    // (one that failed keeps what it has, and can be tried again)
                    let from = state.and_then(|s| if status == "active" { Download::continue_from(&s, req.clone()) } else { Download::paused_from(&s, req.clone()) }.ok());
                    let d = from.unwrap_or_else(|| {
                        // nothing to go on from, or its notes are broken: it begins again
                        let d = Download::ended(req, l.target, if status == "paused" || status == "active" { Phase::Paused } else { Phase::Failed(String::new()) });
                        if status == "active" {
                            d.resume();
                        }
                        d
                    });
                    if status == "error" {
                        d.failed(l.error.unwrap_or_else(|| "the download was not finished".into()));
                    }
                    self.http.lock().unwrap().push(HttpJob { gid: l.gid, download: d, dir: l.dir, private: false, cookie });
                }
            }
        }
        self.next.store(top + 1, Ordering::SeqCst);
    }

    /// Writes `jobs.json` (after any change, and now and then while downloads run).
    pub fn save(&self) {
        let mut list: Vec<Listed> = Vec::new();
        for j in self.http.lock().unwrap().iter().filter(|j| !j.private) {
            let s = j.download.status();
            let (status, error) = match &s.phase {
                Phase::Done(_) => ("complete", None),
                Phase::Failed(e) => ("error", Some(e.clone())),
                Phase::Cancelled => ("removed", None),
                Phase::Starting | Phase::Running => ("active", None),
                Phase::Paused => ("paused", None),
            };
            list.push(Listed { gid: j.gid, url: j.download.url(), dir: j.dir.clone(), target: j.download.target(), asked: matches!(status, "error" | "active" | "paused").then(|| Asked::of(j.download.request(), j.cookie.clone())), status: status.into(), error });
        }
        for e in self.ended.lock().unwrap().iter() {
            let (status, error) = match &e.phase {
                Phase::Done(_) => ("complete", None),
                Phase::Failed(m) => ("error", Some(m.clone())),
                _ => ("removed", None),
            };
            list.push(Listed { gid: e.gid, url: e.url.clone(), dir: e.dir.clone(), target: e.target.clone(), status: status.into(), error, asked: None });
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&list) {
            // (looked at every few seconds, and written only when something is new)
            let mut last = self.written.lock().unwrap();
            if *last != bytes && foolmoon_core::shared::write(&self.jobs_file(), &bytes).is_ok() {
                *last = bytes;
            }
        }
    }

    pub fn is_private(&self, gid: u64) -> bool {
        self.http.lock().unwrap().iter().any(|j| j.gid == gid && j.private)
    }
    /// Stops what a private window started and takes its unfinished files away.
    pub fn end_private(&self) {
        let list: Vec<Download> = self.http.lock().unwrap().iter().filter(|j| j.private).map(|j| j.download.clone()).collect();
        for d in &list {
            d.cancel();
        }
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while list.iter().any(|d| matches!(d.status().phase, Phase::Starting | Phase::Running)) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    pub fn add_http(&self, mut req: Request, private: bool) -> u64 {
        // only what goes to the Downloads folder: a folder that was chosen is meant
        if self.plan.kept().sort && same_folder(&req.dir, &self.downloads) {
            req.folder = Some(crate::plan::folder_of);
        }
        let gid = self.next.fetch_add(1, Ordering::SeqCst);
        let dir = req.dir.clone();
        let cookie = req.cookie.as_deref().filter(|_| !private).and_then(crate::seal::seal);
        let download = Download::start(req);
        self.http.lock().unwrap().push(HttpJob { gid, download, dir, private, cookie });
        self.save();
        self.plan.began();
        gid
    }

    pub fn http(&self, gid: u64) -> Option<Download> {
        self.http.lock().unwrap().iter().find(|j| j.gid == gid).map(|j| j.download.clone())
    }

    pub fn http_dir(&self, gid: u64) -> Option<PathBuf> {
        self.http.lock().unwrap().iter().find(|j| j.gid == gid).map(|j| j.dir.clone())
    }

    pub fn http_jobs(&self) -> Vec<(u64, Download, PathBuf)> {
        self.http.lock().unwrap().iter().map(|j| (j.gid, j.download.clone(), j.dir.clone())).collect()
    }

    pub fn ended(&self) -> Vec<EndedJob> {
        self.ended.lock().unwrap().clone()
    }

    /// Forgets a download that has ended (aria2's removeDownloadResult). False when it is still going.
    pub fn forget(&self, gid: u64) -> bool {
        if let Named::Guest(id) = named(gid) {
            return self.guests.forget(id);
        }
        let mut http = self.http.lock().unwrap();
        if let Some(i) = http.iter().position(|j| j.gid == gid) {
            if matches!(http[i].download.status().phase, Phase::Done(_) | Phase::Failed(_) | Phase::Cancelled) {
                http.remove(i);
                drop(http);
                self.save();
                return true;
            }
            return false;
        }
        drop(http);
        let mut ended = self.ended.lock().unwrap();
        let before = ended.len();
        ended.retain(|e| e.gid != gid);
        let gone = ended.len() != before;
        drop(ended);
        if gone {
            self.save();
        }
        gone
    }
}

/// `%LOCALAPPDATA%\MoonGet`, where the program keeps its lists, its torrent session and `rpc.json`.
pub fn default_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("MoonGet")
}

fn same_folder(a: &Path, b: &Path) -> bool {
    let plain = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    plain(a) == plain(b)
}

/// The user's Downloads folder.
pub fn default_downloads() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join("Downloads")
}

pub fn ensure_dir(p: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(p)
}
