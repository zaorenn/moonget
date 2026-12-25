//! MoonGet's settings in FoolMoon's Settings (`foolmoon_core::prefs`): how fast all downloads together may go and when, where files
//! go, what follows the last one, and how long a finished torrent goes on seeding. MoonGet has no window of its own to change them in. The seeding limits are kept in `seeding.json` as they
//! always were, the rest in `settings.json` beside it (plan.rs); what is changed in FoolMoon is a wish carried out here.

use std::sync::Arc;

use foolmoon_core::prefs::{self, Choice, Item, Kind, Page, Sheet};
use mg_torrent::seeding::Limits;
use serde_json::json;

use crate::hub::Hub;
use crate::plan::{After, Kept};

const ID: &str = "moonget";
const MB: u64 = 1024 * 1024;
const SPEEDS: [u64; 9] = [0, MB / 2, MB, 2 * MB, 5 * MB, 10 * MB, 25 * MB, 50 * MB, 100 * MB];
/// The hours of a day, and before them "any time".
const HOURS: [f64; 25] = {
    let mut h = [-1.0; 25];
    let mut i = 1;
    while i < 25 {
        h[i] = (i - 1) as f64;
        i += 1;
    }
    h
};
const RATIOS: [f64; 7] = [0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 5.0];
/// Minutes; 0 is for "no limit" here (in `seeding.json` that is null, and 0 would end it at once).
const TIMES: [f64; 7] = [0.0, 30.0, 60.0, 180.0, 720.0, 1440.0, 10080.0];

/// Speaks for MoonGet from now on: its settings are put up, and again after each change.
pub fn start(hub: &Arc<Hub>) {
    mg_engine::pace::set_limit(hub.plan.kept().speed);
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
            "speed" => {
                mg_engine::pace::set_limit(n as u64);
                hub.plan.set(&hub.data, |k| k.speed = n as u64);
            }
            "from" => hub.plan.set(&hub.data, |k| k.from = (n >= 0.0).then_some(n as u8)),
            "until" => hub.plan.set(&hub.data, |k| k.until = n as u8),
            "sort" => hub.plan.set(&hub.data, |k| k.sort = value.as_bool().unwrap_or(false)),
            "router" => hub.plan.set(&hub.data, |k| k.router = value.as_bool().unwrap_or(false)),
            "after" => hub.plan.set(&hub.data, |k| k.after = serde_json::from_value(value.clone()).unwrap_or_default()),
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

fn now(hub: &Hub) -> Sheet {
    sheet(hub.plan.kept(), hub.seeding.defaults(), foolmoon_core::system::turkish())
}

fn sheet(k: Kept, limits: Limits, tr: bool) -> Sheet {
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
    let hour_name = |n: f64| if n < 0.0 { t("Any time", "Her zaman") } else { format!("{:02}:00", n as u8) };
    Sheet {
        app: ID.into(),
        version: env!("CARGO_PKG_VERSION").into(),
        lang: if tr { "tr" } else { "en" }.into(),
        pages: vec![Page {
            id: "downloads".into(),
            title: t("Downloads", "İndirmeler"),
            items: vec![
                choice("speed", &SPEEDS.map(|b| b as f64), k.speed as f64, 0.0, speed_name, true).named(
                    t("Most speed", "En yüksek hız"),
                    t("For all downloads together. A focus session may slow them further", "Bütün indirmeler için birlikte. Odak oturumu bunu daha da düşürebilir"),
                ),
                choice("from", &HOURS, k.from.map_or(-1.0, f64::from), -1.0, hour_name, false).named(
                    t("Download from", "İndirme başlangıcı"),
                    t("Outside these hours downloads wait and go on by themselves. One you start by hand runs at once", "Bu saatlerin dışında indirmeler bekler, saati gelince kendisi devam eder. Elle başlattığın hemen iner"),
                ),
                choice("until", &HOURS[1..], f64::from(k.until), 0.0, hour_name, false).named(
                    t("Download until", "İndirme bitişi"),
                    t("Counts when a starting hour is set. MoonGet has to be running", "Başlangıç saati seçiliyse geçerli. MoonGet'in açık olması gerekir"),
                ),
                Item {
                    key: "after".into(),
                    kind: Kind::Choice,
                    value: json!(k.after),
                    default: json!(After::Nothing),
                    choices: [(After::Nothing, t("Do nothing", "Bir şey yapma")), (After::Sleep, t("Put the PC to sleep", "Bilgisayarı uyut")), (After::Off, t("Shut down the PC", "Bilgisayarı kapat"))].into_iter().map(|(a, label)| Choice { value: json!(a), label }).collect(),
                    words: t("shutdown sleep when finished", "kapat uyut indirme bitince"),
                    ..Item::default()
                }
                .named(
                    t("When all is done", "Bitince"),
                    t("Once, after the downloads that run now. Before a shutdown Windows warns you a minute ahead", "Bir kez, şimdiki indirmeler bitince. Kapatmadan bir dakika önce Windows uyarır"),
                ),
                Item { key: "sort".into(), kind: Kind::Switch, value: json!(k.sort), default: json!(false), words: t("folder kind type tidy", "klasör tür düzen ayır"), ..Item::default() }.named(
                    t("Sort by kind", "Türüne göre ayır"),
                    t("Videos, music, pictures, documents, archives and programs each get a folder in Downloads", "Video, müzik, resim, belge, arşiv ve programlar İndirilenler'de kendi klasörüne gider"),
                ),
                choice("ratio", &RATIOS, limits.ratio, Limits::default().ratio, ratio_name, false).named(
                    t("Seed until", "Ne kadar paylaşsın"),
                    t("A finished torrent stops once it has sent this many times its size", "Biten torrent, boyutunun bu kadar katını gönderince durur"),
                ),
                choice("time", &TIMES, limits.time_minutes.unwrap_or(0.0), 0.0, time_name, false).named(
                    t("Seed for at most", "En çok ne süre paylaşsın"),
                    t("Whichever limit is reached first ends it", "Hangi sınıra önce ulaşılırsa orada biter"),
                ),
                Item { key: "router".into(), kind: Kind::Switch, value: json!(k.router), default: json!(false), words: t("upnp port modem peers", "upnp port modem bağlantı"), ..Item::default() }.named(
                    t("Open a port on the router", "Modemde kapı aç"),
                    t("More people can reach you, so torrents may get faster. Counts from MoonGet's next start", "Sana daha çok kişi ulaşabilir, torrentler hızlanabilir. MoonGet bir daha açıldığında geçerli olur"),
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
    use serde_json::Value;

    #[test]
    fn every_value_is_one_of_its_own_choices() {
        for tr in [false, true] {
            for (speed, ratio, time) in [(0, 1.0, None), (700 * 1024, 1.25, Some(45.0)), (3 * MB, 0.0, Some(4320.0))] {
                let k = Kept { speed, from: time.map(|_| 23), until: 7, after: After::Off, sort: true, router: true };
                let s = sheet(k, Limits { ratio, time_minutes: time }, tr);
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
        let s = sheet(Kept { speed: 700 * 1024, ..Kept::default() }, Limits::default(), true);
        assert_eq!(s.item("speed").unwrap().choices[2].label, "700 KB/sn");
        assert_eq!(s.item("ratio").unwrap().choices[1].label, "0,5×");
        assert_eq!(s.item("from").unwrap().choices[2].label, "01:00");
        assert!(s.item("after").unwrap().takes(&json!("off")) && !s.item("until").unwrap().takes(&json!(-1.0)));
        assert_eq!(s.item("time").unwrap().choices[6].label, "7 gün");
    }
}
