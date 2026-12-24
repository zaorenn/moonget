//! What the family did lately, each app in its own small list in the shared folder (`seen.<app>.json`): the pages MoonBrowser
//! showed, the commands run in MoonTerm, the folders opened in MoonFiles, the notes opened in MoonNotes, the files MoonGet
//! finished. The launcher's search finds them (Ekosistem araması) and the notch lays them on one line of the day (Ortak zaman
//! çizelgesi, Ay Saati). Kept on this PC only; turned off with the shared flag `timeline` (system.json): then nothing is noted
//! and the lists are emptied.
//!
//! [{"kind":"page","title":"Rust","sub":"https://rust-lang.org/","args":["https://rust-lang.org/"],"at":1797559144000}, …]
//!
//! A note costs a push into memory; one thread writes what came every few seconds, and only then (never on the caller's thread).

use serde::{Deserialize, Serialize};
use std::sync::{Mutex, Once};
use std::time::Duration;

use crate::shared;

/// The most kept for each app.
pub const MOST: usize = 300;
const EVERY: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Item {
    /// page, command, folder, file, note, download.
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub sub: String,
    /// What starts the app on it again (as handoff's: the launcher checks them before it does).
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub at: u64,
}

pub fn file(app: &str) -> std::path::PathBuf {
    shared::path(&format!("seen.{app}.json"))
}

/// Whether the family keeps the lists (on unless the user turned it off).
pub fn on() -> bool {
    shared::flag("timeline").unwrap_or(true)
}

/// Turns the lists on or off; off empties them.
pub fn set_on(on: bool) -> std::io::Result<()> {
    shared::set_flag("timeline", on)?;
    if !on {
        for app in apps_listed() {
            let _ = std::fs::remove_file(file(&app));
        }
    }
    Ok(())
}

/// A command that may carry a secret (a password, a token, a key) is never noted. Pure.
pub fn secret(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    const WORDS: [&str; 13] = [
        "password", "passwd", "pwd=", "secret", "token", "apikey", "api_key", "api-key", "bearer ", "authorization", "--pass",
        "private_key", "credential",
    ];
    // "-p" is a password only to the database clients (to cargo it is a package)
    let first = t.split_whitespace().next().unwrap_or("");
    let db = ["mysql", "mysqladmin", "mysqldump", "mariadb", "sshpass", "mongo", "mongosh", "redis-cli"].iter().any(|c| first.trim_end_matches(".exe").ends_with(c));
    WORDS.iter().any(|w| t.contains(w)) || (db && t.split_whitespace().any(|w| w.starts_with("-p") || w == "-a")) || t.split_whitespace().any(|w| w.len() >= 32 && w.chars().all(|c| c.is_ascii_alphanumeric() || "-_=+/".contains(c)) && w.chars().any(|c| c.is_ascii_digit()))
}

/// The list with one more, newest first: the same kind and title (and sub) is kept once, at its latest. Pure.
pub fn with(mut list: Vec<Item>, new: Item) -> Vec<Item> {
    list.retain(|i| !(i.kind == new.kind && i.title == new.title && i.sub == new.sub));
    list.insert(0, new);
    list.truncate(MOST);
    list
}

static PENDING: Mutex<Vec<(String, Item)>> = Mutex::new(Vec::new());
static STARTED: Once = Once::new();

/// Notes something done in `app`. Nothing when the lists are off, the title is empty, or a command may hold a secret.
pub fn note(app: &str, kind: &str, title: &str, sub: &str, args: Vec<String>) {
    let title = title.trim();
    if title.is_empty() || (kind == "command" && secret(title)) {
        return;
    }
    let item = Item { kind: kind.into(), title: title.chars().take(300).collect(), sub: sub.chars().take(500).collect(), args, at: shared::now_ms() };
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("foolmoon-recent".into()).spawn(|| loop {
            std::thread::sleep(EVERY);
            flush();
        });
    });
    if let Ok(mut p) = PENDING.lock() {
        p.push((app.to_string(), item));
    }
}

/// Writes what came (the writer does it every few seconds; a test or a program about to end may do it now).
pub fn flush() {
    let came = std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()));
    if came.is_empty() || !on() {
        return;
    }
    let mut apps: Vec<&str> = came.iter().map(|(a, _)| a.as_str()).collect();
    apps.dedup();
    apps.sort();
    apps.dedup();
    for app in apps {
        // one app writes its own list (its main program only), so no lock is needed
        let p = file(app);
        let mut list: Vec<Item> = shared::read(&p).unwrap_or_default();
        for (_, item) in came.iter().filter(|(a, _)| a == app) {
            list = with(list, item.clone());
        }
        if let Ok(bytes) = serde_json::to_vec(&list) {
            let _ = shared::write(&p, &bytes);
        }
    }
}

fn apps_listed() -> Vec<String> {
    std::fs::read_dir(shared::dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some(e.file_name().to_string_lossy().strip_prefix("seen.")?.strip_suffix(".json")?.to_string()))
        .collect()
}

/// Everything noted since `since_ms`, of every app, newest first.
pub fn all(since_ms: u64) -> Vec<(String, Item)> {
    let mut out: Vec<(String, Item)> = apps_listed()
        .into_iter()
        .flat_map(|app| shared::read::<Vec<Item>>(&file(&app)).unwrap_or_default().into_iter().filter(|i| i.at >= since_ms).map(move |i| (app.clone(), i)))
        .collect();
    out.sort_by_key(|x| std::cmp::Reverse(x.1.at));
    out
}

/// Whether every word of `query` is in the item's title or sub (case and Turkish dotted letters folded). Pure.
pub fn matches(item: &Item, query: &str) -> bool {
    let fold = |s: &str| s.replace('İ', "i").replace('I', "ı").to_lowercase().replace('ı', "i");
    let hay = fold(&format!("{} {}", item.title, item.sub));
    let words: Vec<String> = query.split_whitespace().map(fold).collect();
    !words.is_empty() && words.iter().all(|w| hay.contains(w.as_str()))
}

/// The newest `limit` that say the words.
pub fn find(query: &str, limit: usize) -> Vec<(String, Item)> {
    all(0).into_iter().filter(|(_, i)| matches(i, query)).take(limit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(kind: &str, title: &str, at: u64) -> Item {
        Item { kind: kind.into(), title: title.into(), at, ..Default::default() }
    }

    #[test]
    fn the_same_thing_again_moves_to_the_top_and_the_list_has_an_end() {
        let l = with(with(vec![], it("page", "Rust", 1)), it("page", "Docs", 2));
        let l = with(l, it("page", "Rust", 3));
        assert_eq!(l.iter().map(|i| (i.title.as_str(), i.at)).collect::<Vec<_>>(), [("Rust", 3), ("Docs", 2)]);
        let many = (0..MOST as u64 + 20).fold(vec![], |l, n| with(l, it("command", &format!("ls {n}"), n)));
        assert_eq!(many.len(), MOST);
    }

    #[test]
    fn secrets_are_never_noted_and_words_are_found_in_any_order() {
        assert!(secret("curl -H 'Authorization: Bearer x' api"));
        assert!(secret("mysql -u root -p hunter2"));
        assert!(secret("export GH=ghp_1a2b3c4d5e6f7g8h9i0j1k2l3m4n5o6p7q8r"));
        assert!(!secret("cargo test --release -p moonterm"));
        let i = Item { kind: "page".into(), title: "İstanbul hava durumu".into(), sub: "https://weather.test/ist".into(), ..Default::default() };
        assert!(matches(&i, "hava istanbul"));
        assert!(matches(&i, "WEATHER"));
        assert!(!matches(&i, "ankara"));
    }

    #[test]
    fn notes_are_written_together_found_and_gone_when_turned_off() {
        let d = std::env::temp_dir().join(format!("fm-recent-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let _g = crate::shared::tests_env::lock();
        std::env::set_var("FOOLMOON_SHARED", &d);
        note("moonterm", "command", "cargo build --release", "C:\\src", vec![]);
        note("moonterm", "command", "git push --password x", "C:\\src", vec![]);
        note("moonbrowser", "page", "Rust docs", "https://doc.rust-lang.org/", vec![]);
        flush();
        let got: Vec<_> = find("rust", 10).into_iter().map(|(a, i)| (a, i.title)).collect();
        assert_eq!(got, [("moonbrowser".to_string(), "Rust docs".to_string())]);
        assert_eq!(all(0).len(), 2, "the command with a secret was not noted");
        set_on(false).unwrap();
        assert!(all(0).is_empty());
        note("moonterm", "command", "ls", "", vec![]);
        flush();
        assert!(all(0).is_empty(), "nothing is noted while off");
        let _ = std::fs::remove_dir_all(&d);
    }
}
