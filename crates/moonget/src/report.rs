//! What the downloads are doing, said to the rest of the family in the shared `downloads.json` (`%APPDATA%\FoolMoon\shared`):
//! how many run, how far they are together, and the last one that finished. The launcher's notch draws a thin ring from it and
//! says when one is done, without asking MoonGet anything: it watches the file, so nothing runs on its side while nothing
//! changes. Written only when what it shows changes (a whole percent, the count, a finished file), at most twice a second
//! while something runs and not at all while nothing does.
//!
//! While one runs it is written again at least every 5 s, so a reader can tell a stalled download from a MoonGet that ended
//! without saying so (its `at` grows old).
//!
//! {"at":1797559144000,"active":2,"done":5242880,"total":10485760,"speed":1048576,"finished":{"name":"x.iso","at":1797559144000,"path":"C:\\…\\x.iso"}}

use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct Finished {
    pub name: String,
    pub at: u64,
    /// Where it is: the file, or a torrent's folder.
    pub path: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct Summary {
    /// When it was written: one that says something runs but is old was left by a MoonGet that is gone.
    pub at: u64,
    pub active: usize,
    pub done: u64,
    pub total: u64,
    pub speed: u64,
    pub finished: Option<Finished>,
}

impl Summary {
    /// What the ring shows of it: the count and a whole percent (the bytes and the speed move all the time).
    fn shown(&self) -> (usize, u64, Option<&str>) {
        let pct = if self.total > 0 { self.done.saturating_mul(100) / self.total } else { 0 };
        (self.active, pct, self.finished.as_ref().map(|f| f.name.as_str()))
    }
}

fn num(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(|x| x.as_str()).and_then(|s| s.parse().ok()).or_else(|| v.get(k).and_then(|x| x.as_u64())).unwrap_or(0)
}

/// A download's name: its torrent's, else its first file's.
fn name_of(v: &Value) -> String {
    if let Some(n) = v.pointer("/bittorrent/info/name").and_then(|x| x.as_str()) {
        return n.to_string();
    }
    let path = v.pointer("/files/0/path").and_then(|x| x.as_str()).unwrap_or_default();
    path.rsplit(['\\', '/']).next().unwrap_or_default().to_string()
}

/// Follows the list from one look to the next.
#[derive(Default)]
pub struct Reporter {
    /// The downloads already complete at the last look (none is announced on the first look: they were done before).
    complete: Option<HashSet<String>>,
    finished: Option<Finished>,
    last: Option<(usize, u64, Option<String>)>,
    /// The ones that finished at this look: (name, where it is), for the family's list of what was done (foolmoon_core::recent).
    pub just: Vec<(String, String)>,
}

impl Reporter {
    /// The summary of an aria2-style list (MoonGet's `aria2.tellStatus` values), and whether it differs from what was last said.
    pub fn look(&mut self, list: &[Value], now_ms: u64) -> (Summary, bool) {
        let mut s = Summary { at: now_ms, ..Summary::default() };
        let mut complete = HashSet::new();
        self.just.clear();
        for v in list {
            let gid = v.get("gid").and_then(|g| g.as_str()).unwrap_or_default().to_string();
            // (a torrent that is there and only shares is done)
            let shares = v["hdSeeding"] == true;
            match v.get("status").and_then(|x| x.as_str()).filter(|_| !shares).unwrap_or(if shares { "complete" } else { "" }) {
                "active" => {
                    s.active += 1;
                    s.done += num(v, "completedLength");
                    s.total += num(v, "totalLength");
                    s.speed += num(v, "downloadSpeed");
                }
                "complete" => {
                    if self.complete.as_ref().is_some_and(|c| !c.contains(&gid)) {
                        let name = name_of(v);
                        // one from a private window is not told to anybody
                        if !name.is_empty() && v["hdPrivate"] != true {
                            let at = v.pointer("/files/0/path").and_then(|x| x.as_str()).unwrap_or_default().to_string();
                            let whole = std::path::Path::new(&at).ancestors().find(|p| p.file_name().is_some_and(|f| f == name.as_str())).map_or_else(|| at.clone(), |p| p.display().to_string());
                            self.just.push((name.clone(), at));
                            self.finished = Some(Finished { name, at: now_ms, path: whole });
                        }
                    }
                    complete.insert(gid);
                }
                _ => {}
            }
        }
        self.complete = Some(complete);
        s.finished = self.finished.clone();
        let shown = s.shown();
        let key = (shown.0, shown.1, shown.2.map(str::to_string));
        let changed = self.last.as_ref() != Some(&key);
        self.last = Some(key);
        (s, changed)
    }
}

/// Writes the summary where the family reads it.
pub fn say(s: &Summary) {
    if let Ok(bytes) = serde_json::to_vec(s) {
        let _ = foolmoon_core::shared::write(&foolmoon_core::shared::path("downloads.json"), &bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn running(gid: &str, done: u64, total: u64) -> Value {
        json!({ "gid": gid, "status": "active", "completedLength": done.to_string(), "totalLength": total.to_string(), "downloadSpeed": "100", "files": [{ "path": format!("C:\\D\\{gid}.zip") }] })
    }
    fn complete(gid: &str) -> Value {
        json!({ "gid": gid, "status": "complete", "files": [{ "path": format!("C:\\D\\{gid}.zip") }] })
    }

    #[test]
    fn running_downloads_add_up_and_only_a_whole_percent_is_news() {
        let mut r = Reporter::default();
        let (s, changed) = r.look(&[running("a", 25, 100), running("b", 25, 100)], 1);
        assert_eq!((s.active, s.done, s.total, s.speed), (2, 50, 200, 200));
        assert!(changed);
        assert!(!r.look(&[running("a", 25, 100), running("b", 26, 100)], 2).1, "25.25% is still 25%");
        assert!(r.look(&[running("a", 30, 100), running("b", 26, 100)], 3).1);
    }

    #[test]
    fn a_download_that_finishes_is_named_once_but_not_those_done_before() {
        let mut r = Reporter::default();
        let (s, _) = r.look(&[complete("old"), running("a", 50, 100)], 1);
        assert_eq!(s.finished, None, "finished before MoonGet looked");
        let (s, changed) = r.look(&[complete("old"), complete("a")], 2);
        assert!(changed);
        assert_eq!(s.active, 0);
        assert_eq!(s.finished.map(|f| (f.name, f.at)), Some(("a.zip".into(), 2)));
        assert_eq!(r.just.iter().map(|j| j.0.as_str()).collect::<Vec<_>>(), ["a.zip"], "told once, at the look it finished");
        let (s, changed) = r.look(&[complete("old"), complete("a")], 3);
        assert!(!changed);
        assert_eq!(s.finished.unwrap().at, 2, "kept, not said again");
    }

    #[test]
    fn a_torrent_that_only_shares_is_done_and_a_private_one_is_not_named() {
        let t = |shares: bool| json!({ "gid": "t", "status": "active", "hdSeeding": shares, "bittorrent": { "info": { "name": "Debian" } } });
        let mut r = Reporter::default();
        assert_eq!(r.look(&[t(false)], 1).0.active, 1);
        let (s, _) = r.look(&[t(true)], 2);
        assert_eq!((s.active, s.finished.map(|f| f.name)), (0, Some("Debian".into())));
        let mut done = complete("p");
        done["hdPrivate"] = json!(true);
        r.look(&[done, t(true)], 3);
        assert!(r.just.is_empty());
    }

    #[test]
    fn a_torrent_is_named_by_its_torrent() {
        let v = json!({ "bittorrent": { "info": { "name": "Debian" } }, "files": [{ "path": "x/y.iso" }] });
        assert_eq!(name_of(&v), "Debian");
        assert_eq!(name_of(&json!({ "files": [{ "path": "a/b/c.iso" }] })), "c.iso");
    }
}
