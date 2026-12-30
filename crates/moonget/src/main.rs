//! MoonGet, the download manager of FoolMoon; its window is a page of MoonFiles.
//!
//!   moonget serve [--data <folder>] [--downloads <folder>]
//!       The program MoonFiles starts: a local server on 127.0.0.1 (a free port) with the aria2-compatible JSON-RPC at `/jsonrpc`
//!       and the torrent engine's streams under `/api/...`. Its port and its secret are written to `<data>\rpc.json`.
//!   moonget get <url> [folder]          one download on the command line (to try the engine)
//!   moonget continue <file.hdpart.json> goes on with one
//!   moonget <file.torrent | magnet:...> adds it to the running program (what "Open with" and magnet links run)
//!   moonget --register / --unregister   the browser host, "Open with" for .torrent and the magnet: link, for this user
//!
//! A GUI-subsystem program: started by the shell, the browser or MoonFiles it opens no console window. From a terminal it joins
//! that terminal's console (see `console`), so the command line works as before.
#![windows_subsystem = "windows"]

mod alone;
mod console;
mod guest;
mod host;
mod hub;
mod launch;
mod register;
mod plan;
mod report;
mod rpc;
mod seal;
mod sheet;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{DefaultBodyLimit, Request as HttpRequest, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use mg_engine::{Download, Phase, Request};
use mg_torrent::engine::{Engine, EngineConfig, StorageMode};

use crate::hub::Hub;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // the browser's host talks over its own pipes; everything else may print, and needs the terminal it was started from
    if host::is_native_host(&args) {
        host::run();
        return;
    }
    let has_console = console::attach();
    match args.first().map(String::as_str) {
        Some("serve") => serve(&args[1..]),
        Some("--register") => match register::register() {
            Ok(r) => {
                // one of the FoolMoon apps from now on, before it has ever served: MoonFiles finds it through apps.json
                let _ = foolmoon_core::apps::register("moonget", "MoonGet", env!("CARGO_PKG_VERSION"), "");
                println!("registered for Chrome, Edge, Brave, Chromium and Firefox: {}", r.manifest.display());
                println!("listed in Open with for .torrent files and in Settings > Default apps");
                println!("{}", if r.magnet { "handles magnet: links (nothing else did)" } else { "magnet: links are left to the program that handles them now" });
            }
            Err(e) => {
                console::fail(has_console, &format!("not registered: {e}"));
                std::process::exit(1);
            }
        },
        Some("--unregister") => {
            register::unregister();
            println!("unregistered");
        }
        // the uninstaller's word (the FoolMoon setup kit): take back what --register set, and the line in apps.json
        Some("--leave") => {
            register::unregister();
            let _ = foolmoon_core::apps::forget("moonget");
        }
        Some(_) if !launch::targets(&args).is_empty() => std::process::exit(launch::run(&args, has_console)),
        Some("get") if args.len() >= 2 => {
            let dir = args.get(2).map(PathBuf::from).unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
            follow(Download::start(Request { url: args[1].clone(), dir, ..Default::default() }));
        }
        Some("continue") if args.len() >= 2 => match Download::continue_from(std::path::Path::new(&args[1]), Request::default()) {
            Ok(d) => follow(d),
            Err(e) => {
                eprintln!("{}: {e}", args[1]);
                std::process::exit(2);
            }
        },
        // opened from the Start menu: its window is the downloads page of MoonFiles
        None if !has_console => {
            if !host::open_downloads(&host::places()) {
                console::fail(false, "MoonGet indirmelerini MoonFiles'ın içinde gösterir. Önce MoonFiles'ı kur.\n\nMoonGet shows its downloads inside MoonFiles. Install MoonFiles first.");
                std::process::exit(1);
            }
        }
        _ => {
            console::fail(has_console, "moonget serve [--data <folder>] [--downloads <folder>]\nmoonget get <url> [folder]\nmoonget continue <file.hdpart.json>\nmoonget <file.torrent | magnet:...>\nmoonget --register | --unregister\n\nMoonGet is the download manager of FoolMoon. Its downloads are a page of MoonFiles.");
            std::process::exit(2);
        }
    }
}

/// The value after `--name` among the arguments.
fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn serve(args: &[String]) {
    let data = arg_value(args, "--data").map(PathBuf::from).unwrap_or_else(hub::default_data_dir);
    let downloads = arg_value(args, "--downloads").map(PathBuf::from).unwrap_or_else(hub::default_downloads);
    if let Err(e) = hub::ensure_dir(&data) {
        eprintln!("{}: {e}", data.display());
        std::process::exit(1);
    }
    // one for each user: an app that started another one is shown to the one that runs
    let Some(alone) = alone::take(&data) else {
        alone::point(&data);
        eprintln!("MoonGet runs already");
        return;
    };
    // one of the FoolMoon apps: MoonFiles finds it (and the launcher lists it) through the shared apps.json
    let _ = foolmoon_core::apps::register("moonget", "MoonGet", env!("CARGO_PKG_VERSION"), "");
    let rt = tokio::runtime::Runtime::new().expect("tokio");
    rt.block_on(async move {
        let _alone = alone;
        let engine = match Engine::start(
            EngineConfig { data_dir: data.join("torrent"), default_download_dir: downloads.clone(), storage: StorageMode::Disk, listen_port: 6891, open_router: plan::kept_in(&data).router },
            Arc::new(|_| {}),
        )
        .await
        {
            Ok(e) => e,
            Err(e) => {
                eprintln!("the torrent engine did not start: {e:#}");
                std::process::exit(1);
            }
        };
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.expect("a local port");
        let port = listener.local_addr().expect("its port").port();
        let _ = engine.port.set(port);
        // the file list of a torrent with more than one file waits for the user's choice (MoonFiles asks: hd.choices, hd.choose)
        let _ = engine.set_ask_files(true);
        let _ = engine.set_ask_all_files(true);
        let hub = Arc::new(Hub::new(secret(), data.clone(), downloads, engine.clone()));
        write_rpc_file(&data, port, &hub.token);
        // finished torrents keep seeding until their ratio or time limit
        hub.seeding.spawn();

        // the family sees the downloads (the notch's ring): looked at twice a second while one runs, every 2 s otherwise
        let teller = hub.clone();
        tokio::spawn(async move {
            let mut r = report::Reporter::default();
            let mut said = std::time::Instant::now();
            loop {
                let list = rpc::all(&teller);
                // one limit for everything: files and torrents that run at once get half of it each
                let runs = |kind: &str| list.iter().any(|s| s["hdKind"] == kind && s["status"] == "active" && s["hdSeeding"] != true);
                let both = runs("http") && runs("torrent");
                mg_engine::pace::halve(both);
                teller.torrent.limit_download(mg_engine::pace::limit() / if both { 2 } else { 1 });
                let (s, changed) = r.look(&list, foolmoon_core::shared::now_ms());
                for (name, at) in &r.just {
                    let open = if std::path::Path::new(at).exists() { vec![at.clone()] } else { Vec::new() };
                    foolmoon_core::recent::note("moonget", "download", name, at, open);
                }
                if changed || (s.active > 0 && said.elapsed() >= Duration::from_secs(5)) {
                    report::say(&s);
                    said = std::time::Instant::now();
                }
                tokio::time::sleep(Duration::from_millis(if s.active > 0 { 500 } else { 2000 })).await;
            }
        });

        // Akıllı Odak: a focus session in the launcher slows the downloads down (foolmoon_core::focus), without overwriting the user's own limit
        match foolmoon_core::focus::follow(|m| mg_engine::pace::set_focus_limit(m.map(|m| m.pace()).unwrap_or(0))) {
            Ok(w) => std::mem::forget(w), // for as long as MoonGet runs
            Err(e) => eprintln!("focus sessions are not followed: {e}"),
        }

        // how fast, and how long to seed: set in FoolMoon's Settings
        sheet::start(&hub);
        // the hours downloads run in, and what happens when the last is done
        plan::start(&hub, !hub.data.starts_with(std::env::temp_dir()) && std::env::var_os("FOOLMOON_SHARED").is_none());

        // the list on the disk follows the downloads while they run
        let saver = hub.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(5)).await;
                saver.save();
            }
        });

        let app = Router::new()
            // (a torrent of many files is several MB, and a third more as text)
            .route("/jsonrpc", post(jsonrpc).layer(DefaultBodyLimit::max(96 << 20)))
            .with_state(hub.clone())
            .merge(mg_torrent::server::router(engine))
            .layer(middleware::from_fn_with_state((hub.clone(), port), guard));
        eprintln!("moonget {} on 127.0.0.1:{port}", env!("CARGO_PKG_VERSION"));
        if let Err(e) = axum::serve(listener, app).await {
            eprintln!("the server stopped: {e}");
        }
    });
}

/// 32 random bytes as hex: the secret every request carries.
fn secret() -> String {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).expect("random bytes");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// `<data>\rpc.json`: where MoonFiles finds the program (in the user's own local app data, which other users cannot read).
fn write_rpc_file(data: &std::path::Path, port: u16, token: &str) {
    let v = serde_json::json!({ "port": port, "token": token, "pid": std::process::id(), "version": env!("CARGO_PKG_VERSION") });
    let tmp = data.join("rpc.json.tmp");
    if std::fs::write(&tmp, serde_json::to_vec_pretty(&v).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&tmp, data.join("rpc.json"));
    }
}

/// Ends the program cleanly: the lists written, the torrents paused, `rpc.json` removed.
pub async fn shutdown(hub: &Hub) {
    // (what a private window started leaves nothing behind)
    hub.end_private();
    hub.save();
    // nothing runs once MoonGet is gone: the ring goes
    report::say(&report::Summary::default());
    for (_, d, _) in hub.http_jobs() {
        d.pause();
    }
    hub.torrent.shutdown().await;
    let _ = std::fs::remove_file(hub.data.join("rpc.json"));
    std::process::exit(0);
}

/// Every request: only from this machine's loopback by its own address (no other Host: a web page that names its own domain and
/// points it at 127.0.0.1 is turned away), never from a web page (no Origin), and with the secret: in the JSON-RPC body (as aria2),
/// or for the other routes as `?token=` or the `X-HD-Token` header.
async fn guard(State((hub, port)): State<(Arc<Hub>, u16)>, req: HttpRequest, next: Next) -> Response {
    let headers = req.headers();
    let host_ok = headers.get(header::HOST).and_then(|h| h.to_str().ok()).is_some_and(|h| h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}"));
    if !host_ok || headers.contains_key(header::ORIGIN) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if req.uri().path() != "/jsonrpc" && !token_given(headers, req.uri().query(), &hub.token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    next.run(req).await
}

fn token_given(headers: &HeaderMap, query: Option<&str>, token: &str) -> bool {
    let in_header = headers.get("x-hd-token").and_then(|v| v.to_str().ok()) == Some(token);
    let in_query = query.is_some_and(|q| q.split('&').any(|kv| kv.strip_prefix("token=") == Some(token)));
    in_header || in_query
}

async fn jsonrpc(State(hub): State<Arc<Hub>>, body: bytes::Bytes) -> Response {
    match serde_json::from_slice::<serde_json::Value>(&body) {
        Ok(v) => axum::Json(rpc::handle(&hub, v).await).into_response(),
        Err(e) => axum::Json(serde_json::json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("Parse error: {e}") } })).into_response(),
    }
}

/// The command line's download: its progress on one line until it ends.
fn follow(download: Download) {
    loop {
        let s = download.status();
        match &s.phase {
            Phase::Done(path) => {
                println!("\ndone: {}", path.display());
                return;
            }
            Phase::Failed(e) => {
                eprintln!("\nfailed: {e}");
                std::process::exit(1);
            }
            Phase::Paused | Phase::Cancelled => return,
            _ if s.waiting => eprint!("\r{} waiting for the connection   ", s.name.as_deref().unwrap_or("…")),
            _ => {
                let total = s.total.map(|t| format!("{:.1} MB", t as f64 / 1e6)).unwrap_or_else(|| "?".into());
                eprint!("\r{} {:.1} MB / {total} · {:.1} MB/s · {} connections   ", s.name.as_deref().unwrap_or("…"), s.done as f64 / 1e6, s.speed as f64 / 1e6, s.connections);
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}
