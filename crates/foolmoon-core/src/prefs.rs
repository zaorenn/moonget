//! The settings of every app in one place (the launcher's Settings), with one writer for each file.
//!
//! An app puts up a [`Sheet`]: what it can be set to, how it stands now, in the words its own settings page has. The launcher
//! draws it and never touches the app's files: a change is a wish, written down beside it ([`wish`]). The app takes the wish
//! through its own setter, the one its own page uses, puts up the new sheet and strikes the wish out. An app that is not
//! running takes it when it starts. So an app's settings file still has one writer, whatever was open where.
//!
//! What belongs to one folder, file or profile is not a setting of the app and stays in the app.

use crate::shared;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::PathBuf;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sheet {
    pub app: String,
    pub version: String,
    /// The language its words are in ("tr", "en", …).
    pub lang: String,
    pub pages: Vec<Page>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Page {
    pub id: String,
    pub title: String,
    /// The heading several pages stand under, if any.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub part: String,
    /// The argument with which the app opens this page of its own settings.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub open: String,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub key: String,
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sub: String,
    pub kind: Kind,
    pub value: Value,
    /// What it is without a choice of its own; null when that is not known.
    #[serde(skip_serializing_if = "Value::is_null")]
    pub default: Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<Range>,
    /// Words it is also found by.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub words: String,
    /// It counts after the app's next start.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub later: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Switch,
    Choice,
    Slider,
    Number,
    Text,
    Color,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub value: Value,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Range {
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

/// Whether a value from outside is one this setting can have. An app asks it before its own setter does its checks.
impl Item {
    pub fn takes(&self, v: &Value) -> bool {
        // null: as it came, where the app knows what that is
        if v.is_null() {
            return !self.default.is_null();
        }
        match self.kind {
            Kind::Switch => v.is_boolean(),
            Kind::Choice => self.choices.iter().any(|c| same(&c.value, v)),
            Kind::Slider | Kind::Number => v.as_f64().is_some_and(|n| n.is_finite() && self.range.is_none_or(|r| (r.min..=r.max).contains(&n))),
            Kind::Text => v.as_str().is_some_and(|s| s.len() <= 4096 && !s.contains(['\n', '\r', '\0'])),
            Kind::Color => v.as_str().is_some_and(|s| s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())),
        }
    }
}

impl Sheet {
    pub fn item(&self, key: &str) -> Option<&Item> {
        self.pages.iter().flat_map(|p| &p.items).find(|i| i.key == key)
    }
}

/// Whether two values are one: a number is the same with and without ".0" (a page writes 2.0 as 2).
pub fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}

pub fn sheet_name(app: &str) -> String {
    format!("settings.{app}.json")
}
pub fn wish_name(app: &str) -> String {
    format!("settings.{app}.wish.json")
}
fn sheet_file(app: &str) -> PathBuf {
    shared::path(&sheet_name(app))
}
fn wish_file(app: &str) -> PathBuf {
    shared::path(&wish_name(app))
}
/// An app's id as it may stand in a file's name.
fn sane(app: &str) -> bool {
    !app.is_empty() && app.len() <= 32 && app.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

// ---- the app ----

/// Puts up the sheet; writes nothing when it is the one that is up already.
pub fn show(sheet: &Sheet) -> std::io::Result<()> {
    if !sane(&sheet.app) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let (file, new) = (sheet_file(&sheet.app), serde_json::to_vec(sheet)?);
    if std::fs::read(&file).is_ok_and(|old| old == new) {
        return Ok(());
    }
    shared::write(&file, &new)
}

pub fn sheet(app: &str) -> Option<Sheet> {
    sane(app).then(|| shared::read(&sheet_file(app)))?
}

/// What is wished for and not done yet.
pub fn wishes(app: &str) -> Map<String, Value> {
    if !sane(app) {
        return Map::new();
    }
    shared::read(&wish_file(app)).unwrap_or_default()
}

/// Strikes out what was looked at, done or refused: after the new sheet is up, or the old value would show for a moment. What was
/// wished anew meanwhile stays.
pub fn settle(app: &str, seen: &Map<String, Value>) -> std::io::Result<()> {
    if seen.is_empty() || !sane(app) {
        return Ok(());
    }
    shared::update(&wish_file(app), |m| {
        let was = m.len();
        m.retain(|k, v| seen.get(k) != Some(v));
        m.len() != was
    })
}

// ---- the launcher ----

pub fn wish(app: &str, key: &str, value: Value) -> std::io::Result<()> {
    // only what the app's sheet has: nothing is left lying there that nobody will take
    if !sheet(app).and_then(|s| Some(s.item(key)?.takes(&value))).unwrap_or(false) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    shared::update(&wish_file(app), |m| m.insert(key.into(), value.clone()) != Some(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_wish_is_taken_once_and_a_newer_one_stays() {
        let _one = shared::tests_env::lock();
        let d = std::env::temp_dir().join(format!("fm-prefs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::env::set_var("FOOLMOON_SHARED", &d);
        let items = vec![
            Item { key: "tabs/beside".into(), title: "Yanında aç".into(), value: json!(false), ..Default::default() },
            Item { key: "size".into(), kind: Kind::Slider, value: json!(4), range: Some(Range { min: 0., max: 8., step: 1. }), ..Default::default() },
            Item { key: "end".into(), kind: Kind::Choice, value: json!("a"), choices: vec![Choice { value: json!("a"), label: "A".into() }, Choice { value: json!("b"), label: "B".into() }], ..Default::default() },
        ];
        let s = Sheet { app: "moonfiles".into(), lang: "tr".into(), pages: vec![Page { id: "tabs".into(), items, ..Default::default() }], ..Default::default() };
        assert!(wish("moonfiles", "size", json!(2)).is_err(), "nothing is up yet");
        show(&s).unwrap();
        assert_eq!(sheet("moonfiles"), Some(s));
        for (k, v) in [("size", json!(9)), ("size", json!("2")), ("end", json!("c")), ("tabs/beside", json!(1)), ("nothing", json!(true))] {
            assert!(wish("moonfiles", k, v).is_err(), "{k}");
        }
        wish("moonfiles", "size", json!(2)).unwrap();
        wish("moonfiles", "tabs/beside", json!(true)).unwrap();
        let seen = wishes("moonfiles");
        assert_eq!(seen.len(), 2);
        wish("moonfiles", "size", json!(3)).unwrap();
        settle("moonfiles", &seen).unwrap();
        assert_eq!(Value::Object(wishes("moonfiles")), json!({"size": 3}));
        assert!(show(&Sheet { app: "../x".into(), ..Default::default() }).is_err() && sheet("..").is_none() && wishes("a/b").is_empty());
        std::env::remove_var("FOOLMOON_SHARED");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_choice_is_found_with_or_without_its_point_nought() {
        let ratio = Item { kind: Kind::Choice, choices: vec![Choice { value: json!(2.0), label: "2×".into() }, Choice { value: json!(1.5), label: "1.5×".into() }], ..Default::default() };
        assert!(ratio.takes(&json!(2)) && ratio.takes(&json!(2.0)) && ratio.takes(&json!(1.5)));
        assert!(!ratio.takes(&json!(3)) && !ratio.takes(&json!("2")));
    }

    #[test]
    fn a_colour_and_a_line_of_text_are_checked() {
        let i = |kind| Item { kind, ..Default::default() };
        assert!(i(Kind::Color).takes(&json!("#a0B1c2")) && !i(Kind::Color).takes(&json!("red")) && !i(Kind::Color).takes(&json!("#ğüa12")));
        assert!(i(Kind::Text).takes(&json!("")) && !i(Kind::Text).takes(&json!("a\nb")));
    }
}
