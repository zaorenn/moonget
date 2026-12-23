//! Transfers another FoolMoon app does itself, shown and steered here like any download: a file a friend sends over MoonCall
//! goes from PC to PC, sealed, and never through MoonGet, but it stands in the same list (MoonFiles' page, the notch's ring)
//! with the same pause, resume and cancel.
//!
//! The app says how far each one is a few times a second (`hd.guest`) and is told in the answer what was asked for here
//! meanwhile. Nothing of them is kept on the disk; one the app no longer speaks of goes from the list.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::hub::{GUEST, gid_text};

/// One that runs and was not spoken of for this long was left by an app that is gone.
const LOST: Duration = Duration::from_secs(12);
/// More than anybody has at once; an app that goes wrong does not fill the list.
const MOST: usize = 200;

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Said {
    /// The app's own name for it.
    pub key: String,
    /// Which app does it.
    pub app: String,
    pub name: String,
    /// Whom it comes from.
    #[serde(default)]
    pub from: String,
    /// Where it is, or will be.
    #[serde(default)]
    pub path: String,
    pub total: u64,
    pub done: u64,
    #[serde(default)]
    pub speed: u64,
    /// "active", "paused", "complete", "error" or "gone"
    pub state: String,
}

struct Guest {
    id: u64,
    said: Said,
    at: Instant,
    want: Option<&'static str>,
}

#[derive(Default)]
pub struct Guests {
    list: Mutex<Vec<Guest>>,
    next: AtomicU64,
}

impl Guests {
    /// Takes over what the app says of its transfer. The answer is what was asked for here since: "pause", "resume" or "cancel".
    pub fn say(&self, said: Said) -> Option<&'static str> {
        let mut l = self.list.lock().unwrap();
        let i = l.iter().position(|g| g.said.key == said.key && g.said.app == said.app);
        if said.state == "gone" {
            if let Some(i) = i {
                l.remove(i);
            }
            return None;
        }
        match i {
            Some(i) => {
                let g = &mut l[i];
                (g.said, g.at) = (said, Instant::now());
                g.want.take()
            }
            None => {
                if l.len() >= MOST {
                    l.remove(0);
                }
                l.push(Guest { id: self.next.fetch_add(1, Ordering::SeqCst) + 1, said, at: Instant::now(), want: None });
                None
            }
        }
    }

    /// Asked for here; the app hears it the next time it speaks. False when there is no such transfer.
    pub fn ask(&self, id: u64, what: &'static str) -> bool {
        let mut l = self.list.lock().unwrap();
        let Some(g) = l.iter_mut().find(|g| g.id == id) else { return false };
        g.want = Some(what);
        // it shows at once, not when the app has answered
        match what {
            "pause" => g.said.state = "paused".into(),
            "resume" => g.said.state = "active".into(),
            _ => g.said.state = "removed".into(),
        }
        g.said.speed = 0;
        true
    }

    /// Takes one that ended off the list. False when it still goes.
    pub fn forget(&self, id: u64) -> bool {
        let mut l = self.list.lock().unwrap();
        let Some(i) = l.iter().position(|g| g.id == id && matches!(g.said.state.as_str(), "complete" | "error" | "removed")) else { return false };
        l.remove(i);
        true
    }

    pub fn all(&self) -> Vec<Value> {
        let mut l = self.list.lock().unwrap();
        l.retain(|g| g.said.state != "active" || g.at.elapsed() < LOST);
        l.iter().map(|g| status(g.id, &g.said)).collect()
    }
}

/// As `aria2.tellStatus` answers.
fn status(id: u64, s: &Said) -> Value {
    let dir = Path::new(&s.path).parent().map(|p| p.display().to_string()).unwrap_or_default();
    // one that is still coming has another name on the disk, which nobody is to open
    let path = if s.path.is_empty() { s.name.clone() } else { s.path.clone() };
    json!({
        "gid": gid_text(GUEST | id),
        "status": s.state,
        "totalLength": s.total.to_string(),
        "completedLength": s.done.to_string(),
        "uploadLength": "0",
        "downloadSpeed": s.speed.to_string(),
        "uploadSpeed": "0",
        "connections": "1",
        "dir": dir,
        "errorCode": if s.state == "error" { "1" } else { "0" },
        "errorMessage": "",
        "files": [{ "index": "1", "path": path, "length": s.total.to_string(), "completedLength": s.done.to_string(), "selected": "true", "uris": [] }],
        "hdKind": "guest",
        "hdApp": s.app,
        "hdFrom": s.from,
        "hdKey": s.key,
        "hdResumable": true,
        "hdSegments": [[0, s.total, s.done, s.state == "active"]],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(done: u64, state: &str) -> Said {
        Said { key: "a".into(), app: "MoonCall".into(), name: "film.mkv".into(), from: "Elif".into(), path: "C:\\D\\film.mkv".into(), total: 100, done, speed: 10, state: state.into() }
    }

    #[test]
    fn a_friends_file_stands_in_the_list_and_what_is_asked_here_reaches_its_app_once() {
        let g = Guests::default();
        assert_eq!(g.say(said(10, "active")), None);
        let v = g.all();
        assert_eq!((v[0]["status"].as_str(), v[0]["completedLength"].as_str(), v[0]["hdFrom"].as_str()), (Some("active"), Some("10"), Some("Elif")));
        assert!(!g.forget(1), "it still goes");
        assert!(g.ask(1, "pause"));
        assert_eq!(g.all()[0]["status"], "paused", "at once");
        assert_eq!(g.say(said(12, "active")), Some("pause"));
        assert_eq!(g.say(said(12, "paused")), None, "told once");
        assert_eq!(g.say(said(100, "complete")), None);
        assert_eq!(g.all().len(), 1, "the same one");
        assert!(g.forget(1));
        assert!(g.all().is_empty());
        assert!(!g.ask(1, "pause"));
    }

    #[test]
    fn one_the_app_let_go_of_is_gone() {
        let g = Guests::default();
        g.say(said(1, "active"));
        g.say(said(1, "gone"));
        assert!(g.all().is_empty());
        g.say(said(1, "active"));
        g.list.lock().unwrap()[0].at = Instant::now().checked_sub(LOST).unwrap();
        assert!(g.all().is_empty(), "its app went away");
    }
}
