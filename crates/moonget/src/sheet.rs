//! MoonGet's settings in FoolMoon's Settings (`foolmoon_core::prefs`): how fast all downloads together may go, and how long a finished
//! torrent goes on seeding. MoonGet has no window of its own to change them in. The seeding limits are kept in `seeding.json` as they
//! always were, the speed in `settings.json` beside it; what is changed in FoolMoon is a wish carried out here.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use foolmoon_core::prefs::{self, Choice, Item, Kind, Page, Sheet};
use mg_torrent::seeding::Limits;
use serde_json::{Value, json};

use crate::hub::Hub;

const ID: &str = "moonget";
const MB: u64 = 1024 * 1024;
const SPEEDS: [u64; 9] = [0, MB / 2, MB, 2 * MB, 5 * MB, 10 * MB, 25 * MB, 50 * MB, 100 * MB];
const RATIOS: [f64; 7] = [0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 5.0];
/// Minutes; 0 is for "no limit" here (in `seeding.json` that is null, and 0 would end it at once).
const TIMES: [f64; 7] = [0.0, 30.0, 60.0, 180.0, 720.0, 1440.0, 10080.0];

/// Speaks for MoonGet from now on: its settings are put up, and again after each change.
pub fn start(hub: &Arc<Hub>) {
    mg_engine::pace::set_limit(speed_kept(&hub.data));
    if !users(hub) {
        return;
    }
    take(hub);
    let heard = hub.clone();
    match foolmoon_core::shared::watch(&[&prefs::wish_name(ID)], move |_| take(&heard)) {
        Ok(w) => std::mem::forget(w), // for as long as MoonGet runs
        Err(e) => eprintln!("FoolMoon's wishes are not watched: {e}"),
    }
}

/// Whether this is the user's MoonGet (MoonFiles names its folder), not one a test started in a passing folder.
fn users(hub: &Hub) -> bool {
    std::env::var_os("FOOLMOON_SHARED").is_some() || !hub.data.starts_with(std::env::temp_dir())
}

/// Puts the settings up as they are now (also after MoonFiles changed one over the RPC).
pub fn show(hub: &Hub) {
    if !users(hub) {
        return;
    }
    if let Err(e) = prefs::show(&now(hub)) {
        eprintln!("the settings for FoolMoon were not written: {e}");
    }
}

fn take(hub: &Hub) {
    let seen = prefs::wishes(ID);
    let sheet = now(hub);
    for (key, value) in &seen {
        let Some(item) = sheet.item(key).filter(|i| i.takes(value)) else { continue };
        let n = if value.is_null() { item.default.as_f64() } else { value.as_f64() }.unwrap_or(0.0);
        let limits = hub.seeding.defaults();
        match key.as_str() {
            "speed" => set_speed(&hub.data, n as u64),
            "ratio" => hub.seeding.set_limits(Limits { ratio: n, ..limits }),
            "time" => hub.seeding.set_limits(Limits { time_minutes: (n > 0.0).then_some(n), ..limits }),
            _ => {}
        }
    }
    show(hub);
    if let Err(e) = prefs::settle(ID, &seen) {
        eprintln!("FoolMoon's wishes were not struck out: {e}");
    }
}

fn kept(data: &Path) -> PathBuf {
    data.join("settings.json")
}
fn speed_kept(data: &Path) -> u64 {
    let v: Option<Value> = std::fs::read(kept(data)).ok().and_then(|b| serde_json::from_slice(&b).ok());
    v.and_then(|v| v["speed"].as_u64()).unwrap_or(0)
}
fn set_speed(data: &Path, bytes: u64) {
    mg_engine::pace::set_limit(bytes);
    let _ = foolmoon_core::shared::write(&kept(data), &serde_json::to_vec_pretty(&json!({ "speed": bytes })).unwrap_or_default());
}

fn now(hub: &Hub) -> Sheet {
    sheet(mg_engine::pace::user_limit(), hub.seeding.defaults(), foolmoon_core::system::turkish())
}

fn sheet(speed: u64, limits: Limits, tr: bool) -> Sheet {
    let t = |en: &str, turkish: &str| if tr { turkish } else { en }.to_string();
    let decimal = |n: f64| if tr { n.to_string().replace('.', ",") } else { n.to_string() };
    let speed_name = |n: f64| match n as u64 {
        0 => t("No limit", "Sınırsız"),
        b if b < MB => format!("{} KB/{}", b / 1024, t("s", "sn")),
        b => format!("{} MB/{}", decimal((b as f64 / MB as f64 * 10.0).round() / 10.0), t("s", "sn")),
    };
    let ratio_name = |n: f64| if n <= 0.0 { t("No limit", "Sınırsız") } else { format!("{}×", decimal(n)) };
    let time_name = |n: f64| match n as u64 {
        0 => t("No limit", "Sınırsız"),
        m if m % 1440 == 0 => format!("{} {}", m / 1440, t(if m == 1440 { "day" } else { "days" }, "gün")),
        m if m % 60 == 0 => format!("{} {}", m / 60, t(if m == 60 { "hour" } else { "hours" }, "saat")),
        m => format!("{m} {}", t("min", "dk")),
    };
    Sheet {
        app: ID.into(),
        version: env!("CARGO_PKG_VERSION").into(),
        lang: if tr { "tr" } else { "en" }.into(),
        pages: vec![Page {
            id: "downloads".into(),
            title: t("Downloads", "İndirmeler"),
            items: vec![
                choice("speed", &SPEEDS.map(|b| b as f64), speed as f64, 0.0, speed_name, true).named(
                    t("Most speed", "En yüksek hız"),
                    t("For all downloads together. A focus session may slow them further", "Bütün indirmeler için birlikte. Odak oturumu bunu daha da düşürebilir"),
                ),
                choice("ratio", &RATIOS, limits.ratio, Limits::default().ratio, ratio_name, false).named(
                    t("Seed until", "Ne kadar paylaşsın"),
                    t("A finished torrent stops once it has sent this many times its size", "Biten torrent, boyutunun bu kadar katını gönderince durur"),
                ),
                choice("time", &TIMES, limits.time_minutes.unwrap_or(0.0), 0.0, time_name, false).named(
                    t("Seed for at most", "En çok ne süre paylaşsın"),
                    t("Whichever limit is reached first ends it", "Hangi sınıra önce ulaşılırsa orada biter"),
                ),
            ],
            ..Page::default()
        }],
    }
}

trait Named {
    fn named(self, title: String, sub: String) -> Self;
}
impl Named for Item {
    fn named(self, title: String, sub: String) -> Item {
        Item { title, sub, ..self }
    }
}

/// A choice among `offered`; one set in another way (over the RPC) stands among them in its place.
fn choice(key: &str, offered: &[f64], is: f64, fresh: f64, name: impl Fn(f64) -> String, whole: bool) -> Item {
    let value = |n: f64| if whole { json!(n as u64) } else { json!(n) };
    let mut all = offered.to_vec();
    if !all.contains(&is) {
        all.push(is);
        all.sort_by(f64::total_cmp);
    }
    Item {
        key: key.into(),
        kind: Kind::Choice,
        value: value(is),
        default: value(fresh),
        choices: all.into_iter().map(|n| Choice { value: value(n), label: name(n) }).collect(),
        ..Item::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_value_is_one_of_its_own_choices() {
        for tr in [false, true] {
            for (speed, ratio, time) in [(0, 1.0, None), (700 * 1024, 1.25, Some(45.0)), (3 * MB, 0.0, Some(4320.0))] {
                let s = sheet(speed, Limits { ratio, time_minutes: time }, tr);
                for item in &s.pages[0].items {
                    assert!(item.takes(&item.value), "{item:?}");
                    assert!(item.takes(&Value::Null), "{} can go back", item.key);
                    assert!(!item.title.is_empty() && item.choices.iter().all(|c| !c.label.is_empty()));
                    // what comes back from a file is the same number
                    let again: Value = serde_json::from_str(&item.value.to_string()).unwrap();
                    assert!(item.takes(&again));
                }
            }
        }
        let s = sheet(700 * 1024, Limits::default(), true);
        assert_eq!(s.item("speed").unwrap().choices[2].label, "700 KB/sn");
        assert_eq!(s.item("ratio").unwrap().choices[1].label, "0,5×");
        assert_eq!(s.item("time").unwrap().choices[6].label, "7 gün");
    }

    #[test]
    fn the_speed_is_kept() {
        let dir = std::env::temp_dir().join(format!("moonget-sheet-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(speed_kept(&dir), 0);
        set_speed(&dir, 5 * MB);
        assert_eq!(speed_kept(&dir), 5 * MB);
        assert_eq!(mg_engine::pace::user_limit(), 5 * MB);
        set_speed(&dir, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
