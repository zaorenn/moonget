//! The launcher's pages work a look out in TypeScript, the other apps here: both must say the same.
//! `tests/looks.json` is written by `npm run tokens` from `src/ui/material.ts`.

use foolmoon_core::theme::{css, Base, Theme};
use foolmoon_core::{Choice, Color, Material};
use serde_json::Value;

fn near(a: &str, b: &str) -> bool {
    let (a, b) = (Color::parse(a).unwrap().0, Color::parse(b).unwrap().0);
    (0..4).all(|i| (((a >> (i * 8)) & 255) as i32 - ((b >> (i * 8)) & 255) as i32).abs() <= 1)
}
/// Two lists of shadows are the same when their numbers are within a tenth of a pixel and their
/// colours within one step.
fn same_css(a: &str, b: &str) -> bool {
    let split = |s: &str| s.split([' ', ',']).map(str::to_owned).collect::<Vec<_>>();
    let (a, b) = (split(a), split(b));
    let px = |s: &str| s.trim_end_matches("px").parse::<f64>();
    a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| if x.starts_with('#') { near(x, y) } else { x == y || matches!((px(x), px(y)), (Ok(p), Ok(q)) if (p - q).abs() < 0.101) })
}

#[test]
fn says_the_same_as_the_pages() {
    let all: Vec<Value> = serde_json::from_str(include_str!("looks.json")).unwrap();
    assert!(all.len() > 40, "{}", all.len());
    for one in &all {
        let (choice, want) = (&one["choice"], &one["look"]);
        let got = Choice::read(choice).resolve();
        let tokens = serde_json::to_value(got.tokens).unwrap();
        for (k, v) in want["tokens"].as_object().unwrap() {
            let g = &tokens[k];
            let ok = if let Some(b) = v.as_bool() { g.as_bool() == Some(b) } else { near(g.as_str().unwrap(), v.as_str().unwrap()) };
            assert!(ok, "{choice}: {k} is {g}, the pages say {v}");
        }
        assert_eq!(got.material.id(), want["material"]);
        let r = &got.relief;
        for (k, g) in [("raise1", &r.raise1), ("raise2", &r.raise2), ("raise3", &r.raise3), ("sink1", &r.sink1), ("sink2", &r.sink2), ("float", &r.float)] {
            assert!(same_css(&css(g), want["relief"][k].as_str().unwrap()), "{choice}: {k}\n  {}\n  {}", css(g), want["relief"][k]);
        }
    }
}

#[test]
fn every_word_can_be_read() {
    // colours nobody would pick, from a fixed seed
    let mut seed = 0x2545_F491u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for i in 0..700 {
        let material = Material::ALL[i % 7];
        let (a, b, c, d) = (next(), next(), next(), next());
        let finish = serde_json::json!({ "clear": (a % 60) as f64 / 100., "depth": (b % 100) as f64 / 100., "angle": c % 360 }).as_object().unwrap().clone();
        let ink = if i % 3 == 0 { vec![("t".into(), Color(c | 255)), ("t3".into(), Color(d | 255))] } else { vec![] };
        let t = Choice { base: if i % 2 == 0 { Base::Blood } else { Base::New }, material, stone: Some(Color(a | 255)), accent: Some(Color(b | 255)), finish, ink }.resolve().tokens;
        for (what, ink, want) in [("ink1", t.ink1, 6.9), ("ink2", t.ink2, 6.3), ("ink3", t.ink3, 4.5), ("accent", t.accent_ink, 4.5), ("ok", t.ok, 4.4), ("bad", t.bad, 4.4)] {
            for (on, ground) in [("stone", t.stone), ("raise", t.raise), ("sunk", t.sunk), ("canvas", t.canvas), ("float", t.float)] {
                // a middling stone leaves no room for the strongest contrast; black or white is then the best there is
                assert!(ink.contrast(ground) >= want || ink == Color::WHITE || ink == Color::BLACK, "{material:?} {i}: {what} {ink} on {on} {ground} is {:.2}", ink.contrast(ground));
            }
        }
        assert!(t.on_accent.contrast(t.accent) >= 4.4, "{material:?} {i}: {} on {}", t.on_accent, t.accent);
    }
}

#[test]
fn reads_what_older_launchers_wrote() {
    let t = Theme::parse(b"\xEF\xBB\xBF{\"schema\":1,\"base\":\"new\",\"name\":\"Cream\",\"accent\":\"#B8452F\",\"paper\":\"#efe8da\",\"material\":\"paper\",\"opacity\":0.72,\"grain\":true,\"font\":100.0}").unwrap();
    assert_eq!((t.name.as_str(), t.choice.material, t.choice.accent), ("Cream", Material::Paper, Color::parse("#b8452f")));
    assert!(t.choice.resolve().tokens.light);
    // tinted glass as everyone had it becomes the new stone, glass that was set up stays glass
    let plain = Theme::parse(br#"{"base":"blood","material":"glass","opacity":0.72}"#).unwrap();
    assert_eq!(plain.choice.material, Material::Moonstone);
    let own = Theme::parse(br##"{"base":"blood","material":"glass","opacity":0.5,"colors":{"acc":"#112233","t":"#ffffff"}}"##).unwrap();
    assert_eq!((own.choice.material, own.choice.accent), (Material::Glass, Color::parse("#112233")));
    assert_eq!(own.choice.finish["clear"], 0.5);
    // nonsense gives the usual look, not an error; what is not JSON gives nothing
    let odd = Theme::parse(br#"{"material":7,"font":"big","motion":"fast","finish":{"depth":"deep","radius":900}}"#).unwrap();
    assert_eq!((odd.font, odd.motion.as_str(), odd.choice.resolve().finish.radius), (100., "full", 22.));
    assert_eq!(Theme::parse(b"half a fi"), None);
}

#[test]
fn a_bare_choice_of_a_material_only_the_new_launcher_has_is_that_material() {
    // crystal came after the old choice was retired: named alone, without a finish, it is still crystal, not the old default
    let t = Theme::parse(br#"{"choice":{"material":"crystal"}}"#).unwrap();
    assert_eq!(t.choice.material, Material::Crystal);
    assert!(t.choice.resolve().tokens.light);
}

#[test]
fn what_is_saved_reads_back_and_older_apps_understand_it() {
    let d = std::env::temp_dir().join(format!("foolmoon-looks-{}", std::process::id()));
    std::env::set_var("FOOLMOON_SHARED", &d);
    for m in Material::ALL {
        let finish = serde_json::json!({ "depth": 0.7, "clear": 0.3 }).as_object().unwrap().clone();
        let t = Theme { name: "Harbour".into(), choice: Choice { material: m, stone: Color::parse("#14201d"), finish, ink: vec![("t".into(), Color::WHITE)], ..Choice::default() }, font: 110., motion: "reduced".into() };
        t.save().unwrap();
        assert_eq!(Theme::load().unwrap(), t);
        let file = foolmoon_core::shared::path(Theme::FILE);
        let v: Value = foolmoon_core::shared::read(&file).unwrap();
        assert!(["glass", "matte", "paper"].contains(&v["material"].as_str().unwrap()) && v["accent"].as_str().unwrap().len() == 7, "{v}");
        // the same look again is not written again
        let at = v["updatedAt"].clone();
        std::thread::sleep(std::time::Duration::from_millis(5));
        t.save().unwrap();
        assert_eq!(foolmoon_core::shared::read::<Value>(&file).unwrap()["updatedAt"], at);
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn colours_read_and_write() {
    assert_eq!(Color::parse("#f00"), Some(Color(0xFF00_00FF)));
    assert_eq!(Color::parse("#12345678").unwrap().to_string(), "#12345678");
    assert_eq!(Color::parse(" #ABCDEF ").unwrap().to_string(), "#abcdef");
    assert_eq!((Color::parse("red"), Color::parse("#12345"), Color::parse("")), (None, None, None));
    assert_eq!(Color(0x1122_33FF).colorref(), 0x0033_2211);
    assert!((Color::WHITE.contrast(Color::BLACK) - 21.).abs() < 0.01);
}
