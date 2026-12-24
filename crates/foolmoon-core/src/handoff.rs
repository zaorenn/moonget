//! Ay Akışı (handoff): what each app was last doing, so the notch can offer to go on with it. Each app keeps one file of its own in
//! the shared folder, `handoff.<app>.json`: the page in front, the folder open, the terminal's folder, the note being written. No
//! lock is needed (one writer each), nothing is kept but the last thing, and a burst of changes (a folder after a folder) is written
//! once, a moment after it settles. The launcher reads them when the notch opens.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Condvar, Mutex, Once};
use std::time::{Duration, Instant};

use crate::shared;

/// How long a change waits for the next before it is written.
pub const SETTLE: Duration = Duration::from_millis(2500);

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Item {
    /// What it is, in a few words: the page's title, the folder's name.
    pub title: String,
    /// Where it is: the address, the folder's path.
    #[serde(default)]
    pub sub: String,
    /// What the app is started with to go back to it (its program comes from `apps.json`).
    #[serde(default)]
    pub args: Vec<String>,
    /// Unix ms when it was last in front.
    #[serde(default)]
    pub at: u64,
}

pub fn file(app: &str) -> std::path::PathBuf {
    shared::path(&format!("handoff.{app}.json"))
}

#[derive(Default)]
struct Pending {
    due: HashMap<String, (Item, Instant)>,
    written: HashMap<String, Item>,
}

static STATE: Mutex<Option<Pending>> = Mutex::new(None);
static WAKE: Condvar = Condvar::new();
static STARTED: Once = Once::new();

/// What `app` is doing now. Written a moment later, unless something else came meanwhile, and only when it differs from what
/// was written last (the time aside).
pub fn tell(app: &str, title: &str, sub: &str, args: Vec<String>) {
    if title.trim().is_empty() {
        return;
    }
    let item = Item { title: title.trim().to_string(), sub: sub.to_string(), args, at: shared::now_ms() };
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("foolmoon-handoff".into()).spawn(writer);
    });
    if let Ok(mut p) = STATE.lock() {
        p.get_or_insert_with(Pending::default).due.insert(app.to_string(), (item, Instant::now() + SETTLE));
        WAKE.notify_one();
    }
}

/// Whether `new` is worth writing over `old`: something other than the time changed. Pure.
pub fn differs(old: Option<&Item>, new: &Item) -> bool {
    old.is_none_or(|o| o.title != new.title || o.sub != new.sub || o.args != new.args)
}

/// Writes what has settled; sleeps in Windows while there is nothing to write.
fn writer() {
    let Ok(mut g) = STATE.lock() else { return };
    loop {
        let p = g.get_or_insert_with(Pending::default);
        let now = Instant::now();
        let ready: Vec<String> = p.due.iter().filter(|(_, (_, at))| *at <= now).map(|(k, _)| k.clone()).collect();
        for app in ready {
            if let Some((item, _)) = p.due.remove(&app) {
                if differs(p.written.get(&app), &item) {
                    if let Ok(bytes) = serde_json::to_vec(&item) {
                        let _ = shared::write(&file(&app), &bytes);
                    }
                    p.written.insert(app, item);
                }
            }
        }
        let next = p.due.values().map(|(_, at)| *at).min();
        g = match next {
            Some(at) => match WAKE.wait_timeout(g, at.saturating_duration_since(Instant::now())) {
                Ok((g, _)) => g,
                Err(_) => return,
            },
            None => match WAKE.wait(g) {
                Ok(g) => g,
                Err(_) => return,
            },
        };
    }
}

/// Everything the apps were last doing, the latest first, none older than `max_age_ms`.
pub fn all(max_age_ms: u64) -> Vec<(String, Item)> {
    let now = shared::now_ms();
    let mut out: Vec<(String, Item)> = std::fs::read_dir(shared::dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let app = name.strip_prefix("handoff.")?.strip_suffix(".json")?.to_string();
            let item: Item = shared::read(&e.path())?;
            (now.saturating_sub(item.at) <= max_age_ms).then_some((app, item))
        })
        .collect();
    out.sort_by_key(|x| std::cmp::Reverse(x.1.at));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_is_written_once_it_settles_the_last_of_it() {
        // (a folder of its own: never the real shared folder)
        let d = std::env::temp_dir().join(format!("fm-handoff-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let _g = crate::shared::tests_env::lock();
        std::env::set_var("FOOLMOON_SHARED", &d);
        tell("test", "Docs", "C:\\Docs", vec!["C:\\Docs".into()]);
        tell("test", "Music", "C:\\Music", vec!["C:\\Music".into()]);
        assert!(!file("test").exists(), "nothing before it settles");
        std::thread::sleep(SETTLE + Duration::from_millis(700));
        let got = all(60_000);
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].0.as_str(), got[0].1.title.as_str(), got[0].1.args.clone()), ("test", "Music", vec!["C:\\Music".to_string()]));
    }

    #[test]
    fn only_a_real_change_is_written() {
        let a = Item { title: "Rust".into(), sub: "https://rust-lang.org".into(), args: vec!["https://rust-lang.org".into()], at: 1 };
        assert!(differs(None, &a));
        assert!(!differs(Some(&a), &Item { at: 99, ..a.clone() }), "the time alone is no change");
        assert!(differs(Some(&a), &Item { title: "Rust Book".into(), ..a.clone() }));
    }
}
