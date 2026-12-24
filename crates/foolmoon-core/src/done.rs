//! Something that took long in one app is over, and nobody was looking: a command in MoonTerm. The app says so in the shared
//! `done.json`, and the launcher's notch shows it as a notification that opens the app. Only the newest is kept: it is news, not a
//! record (that is [`crate::recent`]).

use serde::{Deserialize, Serialize};

use crate::shared;

pub const FILE: &str = "done.json";
/// What was over sooner than this was waited for anyway.
pub const LONG: std::time::Duration = std::time::Duration::from_secs(15);
const TITLE_MOST: usize = 160;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Done {
    /// The app's id in apps.json.
    pub app: String,
    /// What it was, in one line. Empty when it cannot be told.
    pub title: String,
    pub ok: bool,
    pub secs: u64,
    pub at: u64,
}

impl Done {
    /// One line of what is safe to show: never a command that may carry a password or a key.
    pub fn new(app: &str, title: &str, ok: bool, secs: u64) -> Done {
        let line = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let title = if crate::recent::secret(&line) { String::new() } else { line.chars().take(TITLE_MOST).collect() };
        Done { app: app.into(), title, ok, secs, at: shared::now_ms() }
    }
}

/// Tells the family, off the caller's thread.
pub fn tell(app: &str, title: &str, ok: bool, secs: u64) {
    let d = Done::new(app, title, ok, secs);
    std::thread::spawn(move || {
        let _ = shared::write(&shared::path(FILE), &serde_json::to_vec(&d).unwrap_or_default());
    });
}

pub fn last() -> Option<Done> {
    shared::read(&shared::path(FILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_and_never_a_secret() {
        assert_eq!(Done::new("moonterm", "cargo  build\n --release", true, 90).title, "cargo build --release");
        assert_eq!(Done::new("moonterm", "curl -H 'Authorization: Bearer x' a.b", false, 90).title, "");
        assert_eq!(Done::new("moonterm", &"ş".repeat(900), true, 90).title.chars().count(), TITLE_MOST);
        let old: Done = serde_json::from_str(r#"{"app":"moonterm","new":1}"#).unwrap();
        assert_eq!((old.app.as_str(), old.ok), ("moonterm", false));
    }
}
