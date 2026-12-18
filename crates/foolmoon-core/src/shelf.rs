//! Evrensel Raf (the shelf): a few things put aside to use somewhere else in a moment: files, a piece of text, a link. One shelf
//! for the whole family, in the shared folder (`shelf.json`): what is dropped on the notch is in MoonFiles' shelf pane, what
//! MoonBrowser puts on it is in the notch. Every change is made under the shared files' lock ([`shared::update`]), so two apps
//! adding at once both keep theirs. A program that cannot take the lock (MoonBrowser's chrome) adds through the launcher's
//! command line, `foolmoon.exe --shelf <kind> <value> [from]`.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::shared;

/// No more than this: the shelf is for a moment, not a store; the oldest goes first.
pub const MOST: usize = 24;
/// Text longer than this is cut: the shelf shows it, the clipboard history keeps the whole.
pub const TEXT_MOST: usize = 8000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Item {
    /// "file", "text" or "link".
    pub kind: String,
    /// The path, the text or the address.
    pub value: String,
    /// The app it came from (its id in apps.json), when it said.
    #[serde(default)]
    pub from: String,
    /// Unix ms when it was put on the shelf: also its name for taking it off.
    pub at: u64,
}

impl Item {
    pub fn new(kind: &str, value: &str, from: &str) -> Option<Item> {
        let value = value.trim();
        let ok = match kind {
            "file" => !value.is_empty() && std::path::Path::new(value).is_absolute(),
            "link" => {
                let l = value.to_ascii_lowercase();
                (l.starts_with("https://") || l.starts_with("http://") || l.starts_with("magnet:")) && !value.contains(char::is_whitespace)
            }
            "text" => !value.is_empty(),
            _ => false,
        };
        let value = if kind == "text" { value.chars().take(TEXT_MOST).collect() } else { value.to_string() };
        ok.then(|| Item { kind: kind.into(), value, from: from.into(), at: shared::now_ms() })
    }

    /// What to show for it: a file's name, a link without its scheme, the text's first line.
    pub fn label(&self) -> String {
        match self.kind.as_str() {
            "file" => std::path::Path::new(&self.value).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.value.clone()),
            "link" => self.value.split_once("://").map(|(_, r)| r).unwrap_or(&self.value).trim_end_matches('/').to_string(),
            _ => self.value.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().chars().take(80).collect(),
        }
    }
}

pub fn file() -> std::path::PathBuf {
    shared::path("shelf.json")
}

fn items_of(m: &Map<String, Value>) -> Vec<Item> {
    m.get("items").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

/// What is on the shelf, the latest first.
pub fn all() -> Vec<Item> {
    shared::read::<Map<String, Value>>(&file()).map(|m| items_of(&m)).unwrap_or_default()
}

/// `items` with `new` on top: the same thing put on again moves up instead of being there twice. Pure.
pub fn with(mut items: Vec<Item>, new: Vec<Item>) -> Vec<Item> {
    let mut at = new.first().map(|i| i.at).unwrap_or(0);
    for mut n in new.into_iter().rev() {
        items.retain(|i| !(i.kind == n.kind && i.value.eq_ignore_ascii_case(&n.value) && (n.kind != "text" || i.value == n.value)));
        // the same moment for several: each its own name still
        n.at = at;
        at += 1;
        items.insert(0, n);
    }
    items.truncate(MOST);
    items
}

fn change(f: impl FnOnce(Vec<Item>) -> Vec<Item>) -> std::io::Result<()> {
    shared::update(&file(), |m| {
        let before = items_of(m);
        let after = f(before.clone());
        if after == before {
            return false;
        }
        m.insert("items".into(), serde_json::to_value(&after).unwrap_or_default());
        true
    })
}

/// Puts things on the shelf; how many of them it took.
pub fn add(new: Vec<Item>) -> std::io::Result<usize> {
    let n = new.len();
    if n > 0 {
        change(|items| with(items, new))?;
    }
    Ok(n)
}

/// Takes one thing off (by when it was put on).
pub fn remove(at: u64) -> std::io::Result<()> {
    change(|mut items| {
        items.retain(|i| i.at != at);
        items
    })
}

/// Takes off the things of `kind` that are `values` (a path in any case).
pub fn remove_values(kind: &str, values: &[String]) -> std::io::Result<()> {
    change(|mut items| {
        items.retain(|i| !(i.kind == kind && values.iter().any(|v| v.eq_ignore_ascii_case(&i.value))));
        items
    })
}

/// Takes off everything of a kind ("file"), or everything (None).
pub fn clear(kind: Option<&str>) -> std::io::Result<()> {
    change(|mut items| {
        items.retain(|i| kind.is_some_and(|k| i.kind != k));
        items
    })
}

/// `--shelf <kind> <value> [from]` on a command line: the item it names. Pure but for the clock.
pub fn from_args(args: &[String]) -> Option<Item> {
    let i = args.iter().position(|a| a == "--shelf")?;
    Item::new(args.get(i + 1)?, args.get(i + 2)?, args.get(i + 3).map(String::as_str).unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(kind: &str, v: &str, at: u64) -> Item {
        Item { kind: kind.into(), value: v.into(), from: String::new(), at }
    }

    #[test]
    fn the_same_thing_moves_up_instead_of_twice() {
        let items = vec![it("file", "C:\\a.txt", 2), it("link", "https://x.test", 1)];
        let got = with(items, vec![it("file", "c:\\A.txt", 9)]);
        assert_eq!(got.iter().map(|i| (i.value.as_str(), i.at)).collect::<Vec<_>>(), [("c:\\A.txt", 9), ("https://x.test", 1)]);
        // text is told apart by its case
        let got = with(vec![it("text", "Hello", 1)], vec![it("text", "hello", 5)]);
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn several_at_once_keep_their_order_and_each_its_name() {
        let got = with(vec![], vec![it("file", "C:\\1", 7), it("file", "C:\\2", 7)]);
        assert_eq!(got.iter().map(|i| (i.value.as_str(), i.at)).collect::<Vec<_>>(), [("C:\\1", 8), ("C:\\2", 7)]);
    }

    #[test]
    fn it_holds_no_more_than_most() {
        let many: Vec<Item> = (0..40).map(|n| it("text", &n.to_string(), n)).collect();
        assert_eq!(with(vec![], many).len(), MOST);
    }

    #[test]
    fn only_what_it_says_it_is_goes_on() {
        assert!(Item::new("file", "C:\\Users\\a.txt", "").is_some());
        assert!(Item::new("file", "a.txt", "").is_none(), "a path of its own");
        assert!(Item::new("link", "https://rust-lang.org", "").is_some());
        assert!(Item::new("link", "javascript:alert(1)", "").is_none());
        assert!(Item::new("text", "   ", "").is_none());
        assert!(Item::new("app", "x", "").is_none());
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let i = from_args(&a(&["foolmoon.exe", "--shelf", "link", "https://a.test/x", "moonbrowser"])).unwrap();
        assert_eq!((i.kind.as_str(), i.value.as_str(), i.from.as_str()), ("link", "https://a.test/x", "moonbrowser"));
        assert_eq!(i.label(), "a.test/x");
        assert_eq!(it("text", "\n  first line\nsecond", 0).label(), "first line");
    }

    #[test]
    fn put_on_and_taken_off_in_the_shared_file() {
        let d = std::env::temp_dir().join(format!("fm-shelf-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let _g = crate::shared::tests_env::lock();
        std::env::set_var("FOOLMOON_SHARED", &d);
        add(vec![Item::new("link", "https://a.test", "t").unwrap(), Item::new("file", "C:\\x.bin", "t").unwrap()]).unwrap();
        let all1 = all();
        assert_eq!(all1.len(), 2);
        remove(all1[0].at).unwrap();
        assert_eq!(all().iter().map(|i| i.kind.as_str()).collect::<Vec<_>>(), ["file"]);
        add(vec![Item::new("text", "hi", "t").unwrap()]).unwrap();
        clear(Some("file")).unwrap();
        assert_eq!(all().iter().map(|i| i.kind.as_str()).collect::<Vec<_>>(), ["text"]);
        clear(None).unwrap();
        assert!(all().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
