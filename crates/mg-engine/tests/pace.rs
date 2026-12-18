//! The limit a focus session sets (Akıllı Odak) holds a real download to it. A file of its own: the limit is one for the whole
//! program, and the other download tests are not to be slowed by it.

use mg_engine::{Download, Phase, Request};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

#[test]
fn a_download_keeps_to_the_limit_and_runs_free_again_once_it_is_lifted() {
    const LEN: usize = 768 * 1024;
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let mut c = c;
            let mut req = [0u8; 4096];
            let _ = c.read(&mut req);
            let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {LEN}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n");
            let _ = c.write_all(&vec![7u8; LEN]);
        }
    });
    let dir = std::env::temp_dir().join(format!("mg-pace-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fetch = |name: &str| {
        let t = Instant::now();
        let d = Download::start(Request { url: format!("http://127.0.0.1:{port}/{name}"), dir: dir.clone(), ..Default::default() });
        loop {
            match d.status().phase {
                Phase::Done(_) => break,
                Phase::Failed(e) => panic!("{e}"),
                _ => std::thread::sleep(Duration::from_millis(20)),
            }
            assert!(t.elapsed() < Duration::from_secs(20), "it never finished");
        }
        t.elapsed()
    };
    // 256 KB/s: 768 KB take about three seconds (the first quarter second's worth goes at once)
    mg_engine::pace::set_limit(256 * 1024);
    let slow = fetch("slow.bin");
    mg_engine::pace::set_limit(0);
    let free = fetch("free.bin");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(slow >= Duration::from_millis(2300), "paced: {slow:?}");
    assert!(free < Duration::from_millis(1500), "free: {free:?}");
}
