//! Files, the app list and pipes, as several apps use them at once.
#![cfg(windows)]

use foolmoon_core::{apps, call, pipe, shared, system};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Once};
use std::time::{Duration, Instant};

fn home() -> std::path::PathBuf {
    static ONCE: Once = Once::new();
    let d = std::env::temp_dir().join(format!("foolmoon-core-{}", std::process::id()));
    ONCE.call_once(|| {
        std::fs::create_dir_all(&d).unwrap();
        std::env::set_var("FOOLMOON_SHARED", &d);
    });
    d
}

#[test]
fn many_writers_lose_nothing() {
    let p = home().join("many.json");
    let hands: Vec<_> = (0..8)
        .map(|w| {
            let p = p.clone();
            std::thread::spawn(move || {
                (0..25).for_each(|i| {
                    shared::update(&p, |m| {
                        m.insert(format!("{w}-{i}"), i.into());
                        true
                    })
                    .unwrap()
                })
            })
        })
        .collect();
    // someone reading all the while never sees half a file
    for _ in 0..200 {
        if let Ok(b) = std::fs::read(&p) {
            assert!(shared::parse::<serde_json::Value>(&b).is_some(), "{}", String::from_utf8_lossy(&b));
        }
    }
    hands.into_iter().for_each(|h| h.join().unwrap());
    assert_eq!(shared::read::<serde_json::Map<_, _>>(&p).unwrap().len(), 200);
    assert!(std::fs::read_dir(home()).unwrap().flatten().all(|f| !f.file_name().to_string_lossy().starts_with(".many")), "a temporary file was left behind");
}

#[test]
fn the_app_list_keeps_what_others_wrote() {
    let _one = LIST.lock().unwrap_or_else(|e| e.into_inner());
    home();
    let exe = std::env::current_exe().unwrap().display().to_string();
    shared::update(&shared::path("apps.json"), |m| {
        m.insert("moonfiles".into(), serde_json::json!({ "name": "MoonFiles", "exe": exe, "peekExe": "C:/x/peek.exe", "version": "1.0.0", "updatedAt": 5 }));
        m.insert("gone".into(), serde_json::json!({ "name": "Gone", "exe": "C:/nowhere/gone.exe" }));
        m.insert("odd".into(), "not an app".into());
        true
    })
    .unwrap();
    apps::register("moonfiles", "MoonFiles", "1.1.0", r"\\.\pipe\x").unwrap();
    let a = apps::find("moonfiles").unwrap();
    assert_eq!((a.version.as_str(), a.more["peekExe"].as_str()), ("1.1.0", Some("C:/x/peek.exe")));
    assert!(a.updated_at > 5);
    // nothing changed, nothing is written
    let at = std::fs::metadata(shared::path("apps.json")).unwrap().modified().unwrap();
    apps::register("moonfiles", "MoonFiles", "1.1.0", r"\\.\pipe\x").unwrap();
    assert_eq!(std::fs::metadata(shared::path("apps.json")).unwrap().modified().unwrap(), at);
    assert!(apps::all().iter().all(|(id, _)| id != "gone" && id != "odd"));
    apps::forget("moonfiles").unwrap();
    assert_eq!(apps::find("moonfiles"), None);
}

/// Held by the tests that look at the list of apps: they run side by side and share it.
static LIST: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn a_newer_version_is_noted_until_it_is_there() {
    let _one = LIST.lock().unwrap_or_else(|e| e.into_inner());
    home();
    let exe = std::env::current_exe().unwrap().display().to_string();
    let app = |v: &str| apps::App { name: "Newer".into(), exe: exe.clone(), version: v.into(), ..Default::default() };
    apps::put("newer", app("1.0.0")).unwrap();
    assert_eq!(apps::newer("newer", "1.0.0"), None);
    apps::set_newer("newer", Some("1.1.0")).unwrap();
    apps::put("newer", app("1.0.0")).unwrap();
    assert_eq!(apps::newer("newer", "1.0.0").as_deref(), Some("1.1.0"), "a start of the app does not lose it");
    apps::put("newer", app("1.1.0")).unwrap();
    assert_eq!(apps::newer("newer", "1.1.0"), None);
    apps::set_newer("newer", Some("1.2.0")).unwrap();
    apps::set_newer("newer", None).unwrap();
    assert_eq!(apps::newer("newer", "1.1.0"), None);
    apps::set_newer("not here", Some("1.0.0")).unwrap();
    assert!(apps::find("not here").is_none(), "a note makes no app");
}

#[test]
fn a_change_is_noticed_and_only_once() {
    let d = home();
    let (tx, rx) = mpsc::channel();
    let w = shared::watch(&["seen.json"], move |n| tx.send(n.to_owned()).unwrap()).unwrap();
    shared::write(&d.join("other.json"), b"{}").unwrap();
    shared::write(&d.join("seen.json"), b"{\"a\":1}").unwrap();
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "seen.json");
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "told twice about one change");
    drop(w);
    assert!(matches!(rx.recv_timeout(Duration::from_secs(5)), Err(mpsc::RecvTimeoutError::Disconnected)), "the watching thread did not end");
}

#[test]
fn asks_and_answers() {
    let name = format!(r"\\.\pipe\FoolMoon.test.{}.a", std::process::id());
    assert_eq!(pipe::ask(&name, "anyone?", Duration::from_millis(200)).unwrap_err().kind(), std::io::ErrorKind::NotFound);
    let s = pipe::serve(&name, 3, |q| format!("{}:{}", q.len(), q.to_uppercase())).unwrap();
    assert_eq!(pipe::ask(&name, "ay ışığı", Duration::from_secs(2)).unwrap(), "13:AY IŞIĞI");
    // more than one pipe buffer, both ways
    let long = "x".repeat(700_000);
    assert_eq!(pipe::ask(&name, &long, Duration::from_secs(5)).unwrap().len(), 700_007);
    // many at once
    let hands: Vec<_> = (0..24)
        .map(|i| {
            let n = name.clone();
            std::thread::spawn(move || pipe::ask(&n, &format!("q{i}"), Duration::from_secs(5)).unwrap())
        })
        .collect();
    for (i, h) in hands.into_iter().enumerate() {
        assert_eq!(h.join().unwrap(), format!("{}:Q{i}", format!("q{i}").len()));
    }
    // a second program cannot answer in its place
    assert!(pipe::serve(&name, 1, |_| "not me".into()).is_err());
    drop(s);
    let until = Instant::now() + Duration::from_secs(3);
    while pipe::ask(&name, "still there?", Duration::from_millis(100)).is_ok() {
        assert!(Instant::now() < until, "the server did not stop");
    }
}

#[test]
fn neither_side_waits_for_ever() {
    let name = format!(r"\\.\pipe\FoolMoon.test.{}.b", std::process::id());
    let n = Arc::new(AtomicUsize::new(0));
    let m = n.clone();
    let _s = pipe::serve(&name, 1, move |q| {
        m.fetch_add(1, Ordering::SeqCst);
        match q {
            "slow" => {
                std::thread::sleep(Duration::from_millis(700));
                "late".into()
            }
            "bad" => panic!("a question the app trips over"),
            _ => "fine".into(),
        }
    })
    .unwrap();
    let t = Instant::now();
    assert_eq!(pipe::ask(&name, "slow", Duration::from_millis(150)).unwrap_err().kind(), std::io::ErrorKind::TimedOut);
    assert!(t.elapsed() < Duration::from_millis(500), "{:?}", t.elapsed());
    // someone who connects and says nothing is let go, and the next one is answered
    std::thread::sleep(Duration::from_millis(900));
    let mute = std::fs::OpenOptions::new().read(true).write(true).open(&name).unwrap();
    assert_eq!(pipe::ask(&name, "hello", Duration::from_secs(6)).unwrap(), "fine");
    drop(mute);
    assert_eq!(pipe::ask(&name, "bad", Duration::from_secs(3)).unwrap(), "");
    assert_eq!(pipe::ask(&name, "hello", Duration::from_secs(3)).unwrap(), "fine");
    assert_eq!(n.load(Ordering::SeqCst), 4);
}

#[test]
fn one_copy_at_a_time() {
    let id = format!("test.{}", std::process::id());
    let a = system::only(&id);
    assert!(a.is_some() && system::only(&id).is_none());
    drop(a);
    assert!(system::only(&id).is_some());
    let mine = system::memory(std::process::id()).unwrap();
    assert!((100_000..2_000_000_000).contains(&mine), "{mine}");
    assert_eq!(system::memory(0), None);
    let (tx, rx) = mpsc::channel();
    system::on_battery_saver(move |on| {
        let _ = tx.send(on);
    });
    assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), system::battery_saver());
}

#[test]
fn one_app_says_a_word_to_another() {
    let id = format!("test.{}.call", std::process::id());
    assert!(!call::tell(&id, "quit"), "nobody is there");
    let (tx, rx) = mpsc::channel();
    call::on(&id, "quit", move || {
        let _ = tx.send(());
    }).unwrap();
    for _ in 0..3 {
        assert!(call::tell(&id, "quit"));
        rx.recv_timeout(Duration::from_secs(3)).unwrap();
    }
    assert!(!call::tell(&id, "show"), "another word is another matter");
}
