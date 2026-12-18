//! Akıllı Odak: a focus session started in the launcher (its Focus tab, or "focus 25") is one of three kinds, and every app does
//! its part for the kind chosen. The launcher writes it into the shared `system.json` (`focus`: on or off, `focusMode`: which,
//! `focusBlock`: the sites that wait while working); the others read it, or follow it with [`follow`].
//!
//! * Work (Çalışma): distracting sites wait in MoonBrowser, MoonGet slows down, MoonTask tells of a busy program sooner.
//! * Game (Oyun): MoonGet keeps to a trickle, MoonTask tells of a busy program in the background soonest.
//! * Present (Sunum): nothing pops up or sounds: messages are held, the notch keeps its cards and its sounds to itself.
//!
//! In all three the dock's bells stay quiet and the notch holds messages until the session ends.

use serde_json::{Map, Value};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Once;

use crate::shared;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Work,
    Game,
    Present,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Work, Mode::Game, Mode::Present];

    pub fn word(self) -> &'static str {
        match self {
            Mode::Work => "work",
            Mode::Game => "game",
            Mode::Present => "present",
        }
    }

    pub fn from_word(w: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.word() == w)
    }

    /// The most MoonGet downloads at, bytes a second (its HTTP downloads; torrents have their own limits).
    pub fn pace(self) -> u64 {
        match self {
            Mode::Work => 4 << 20,
            Mode::Game => 512 << 10,
            Mode::Present => 2 << 20,
        }
    }

    /// When MoonTask tells of a busy program: its share of the machine, the share it is calm again under, and for how long.
    pub fn hog_bar(self) -> (f32, f32, u64) {
        match self {
            Mode::Work => (20.0, 12.0, 45),
            Mode::Game => (10.0, 6.0, 20),
            Mode::Present => (25.0, 15.0, 90),
        }
    }
}

/// The sites that wait while working, unless the user gave a list of their own (the launcher writes the one in use).
pub const BLOCK: [&str; 12] = [
    "youtube.com", "tiktok.com", "instagram.com", "facebook.com", "x.com", "twitter.com", "reddit.com", "twitch.tv", "netflix.com",
    "9gag.com", "eksisozluk.com", "kick.com",
];

/// Whether `host` is one of `list` or under one (`m.youtube.com` is youtube.com). Pure.
pub fn blocked(host: &str, list: &[String]) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    let h = h.strip_prefix("www.").unwrap_or(&h);
    list.iter().any(|b| {
        let b = b.trim().trim_start_matches("www.").to_ascii_lowercase();
        !b.is_empty() && (h == b || h.ends_with(&format!(".{b}")))
    })
}

fn of(m: &Map<String, Value>) -> Option<Mode> {
    if m.get("focus").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    // a session from before kinds were told is a working one
    Some(m.get("focusMode").and_then(Value::as_str).and_then(Mode::from_word).unwrap_or(Mode::Work))
}

/// The kind of focus session running now, read from the file.
pub fn mode() -> Option<Mode> {
    shared::read::<Map<String, Value>>(&shared::path("system.json")).as_ref().and_then(of)
}

/// The launcher's: starts (Some) or ends (None) a session of a kind, with the sites that wait while working.
pub fn set(mode: Option<Mode>, block: &[String]) -> std::io::Result<()> {
    shared::update(&shared::path("system.json"), |m| {
        let before = m.clone();
        m.insert("focus".into(), mode.is_some().into());
        match mode {
            Some(k) => {
                m.insert("focusMode".into(), k.word().into());
                m.insert("focusBlock".into(), block.iter().map(|s| Value::from(s.as_str())).collect::<Vec<_>>().into());
            }
            None => {
                m.remove("focusMode");
                m.remove("focusBlock");
            }
        }
        *m != before
    })
}

/// The sites that wait now (empty unless a working session runs).
pub fn block_list() -> Vec<String> {
    let Some(m) = shared::read::<Map<String, Value>>(&shared::path("system.json")) else { return vec![] };
    if of(&m) != Some(Mode::Work) {
        return vec![];
    }
    m.get("focusBlock").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
}

static NOW: AtomicU8 = AtomicU8::new(0);
static FOLLOW: Once = Once::new();

fn code(m: Option<Mode>) -> u8 {
    match m {
        None => 1,
        Some(Mode::Work) => 2,
        Some(Mode::Game) => 3,
        Some(Mode::Present) => 4,
    }
}

/// The kind running now, kept up to date by a watch on the file started the first time it is asked (one thread that sleeps in
/// Windows until the file changes): for a program that asks often, such as MoonTask's every sample.
pub fn current() -> Option<Mode> {
    FOLLOW.call_once(|| {
        NOW.store(code(mode()), Ordering::Relaxed);
        if let Ok(w) = shared::watch(&["system.json"], |_| NOW.store(code(mode()), Ordering::Relaxed)) {
            std::mem::forget(w); // for as long as the program runs
        }
    });
    match NOW.load(Ordering::Relaxed) {
        2 => Some(Mode::Work),
        3 => Some(Mode::Game),
        4 => Some(Mode::Present),
        _ => None,
    }
}

/// Calls `then` now and whenever the kind of session changes (MoonGet's pace).
pub fn follow(mut then: impl FnMut(Option<Mode>) + Send + 'static) -> std::io::Result<shared::Watch> {
    let mut last = mode();
    then(last);
    shared::watch(&["system.json"], move |_| {
        let now = mode();
        if now != last {
            last = now;
            then(now);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_waits_with_its_own_parts_but_not_its_namesakes() {
        let list: Vec<String> = BLOCK.iter().map(|s| s.to_string()).collect();
        assert!(blocked("www.youtube.com", &list));
        assert!(blocked("m.youtube.com", &list));
        assert!(blocked("x.com", &list));
        assert!(!blocked("box.com", &list), "x.com is not every name ending in x.com");
        assert!(!blocked("rust-lang.org", &list));
        assert!(!blocked("youtube.com.evil.test", &list));
    }

    #[test]
    fn the_kind_is_written_and_read_and_gone_when_the_session_ends() {
        let d = std::env::temp_dir().join(format!("fm-focus-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let _g = crate::shared::tests_env::lock();
        std::env::set_var("FOOLMOON_SHARED", &d);
        assert_eq!(mode(), None);
        set(Some(Mode::Game), &[]).unwrap();
        assert_eq!(mode(), Some(Mode::Game));
        assert!(block_list().is_empty(), "nothing waits while gaming");
        set(Some(Mode::Work), &["youtube.com".into()]).unwrap();
        assert_eq!(block_list(), ["youtube.com"]);
        set(None, &[]).unwrap();
        assert_eq!(mode(), None);
        let m: Map<String, Value> = shared::read(&shared::path("system.json")).unwrap();
        assert!(!m.contains_key("focusMode") && m.get("focus") == Some(&Value::Bool(false)));
        let _ = std::fs::remove_dir_all(&d);
    }
}
