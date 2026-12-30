//! The native messaging host: what the browser extension talks to (`moonget.exe --native-host`, started by Chrome or Edge with
//! the extension's origin as its argument). Messages are JSON, each after its length (4 bytes, little-endian), on stdin and stdout.
//!
//!   {"type":"ping"}                          -> {"ok":true,"version":"0.1.0","can":["dir","list"]}
//!   {"type":"add","url":…,"name":…,"referer":…,"cookie":…,"userAgent":…}
//!                                            -> {"ok":true,"gid":"…"} or {"ok":false,"error":"…"}
//!   {"type":"list","gids":["…"]}             -> {"ok":true,"limit":0,"items":[{"gid":…,"status":…,"name":…,"path":…,"total":…,"done":…,
//!                                                "speed":…,"waiting":…,"error":…}]}: those the browser gave before, as they are now
//!   {"type":"do","gid":"…","act":"pause"}    -> {"ok":true}; also "resume", "cancel" and "forget" (off the list, the file stays)
//!   {"type":"limit","speed":5242880}         -> {"ok":true}: the most all downloads together come at, bytes a second (0: no limit)
//!
//! Where the program keeps its data, where downloads go and which MoonFiles shows them come from `host.json` beside the exe,
//! written by MoonFiles when it installs the add-on (`{"data": …, "downloads": …, "MoonFiles": …}`). The running program is found by
//! its `rpc.json` there, and started when it is not running; once a download is added, MoonFiles is asked to show it
//! (`moonfiles.exe --hd-follow=<gid>`, which a running MoonFiles takes as a message to its window).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub struct Places {
    pub data: PathBuf,
    pub downloads: PathBuf,
    pub moonfiles: Option<PathBuf>,
}

pub fn places() -> Places {
    let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_default();
    let v: Value = std::fs::read(exe_dir.join("host.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    let path = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(PathBuf::from);
    Places {
        data: path("data").unwrap_or_else(crate::hub::default_data_dir),
        downloads: path("downloads").unwrap_or_else(crate::hub::default_downloads),
        moonfiles: path("MoonFiles").filter(|p| p.is_file()),
    }
}

/// Whether the program was started as a browser's native messaging host: by Chrome or Edge (the extension's origin as the argument,
/// or `--native-host`), or by Firefox (the path of the host's manifest, then the id of the extension that asked).
pub fn is_native_host(args: &[String]) -> bool {
    match args.first().map(String::as_str) {
        Some("--native-host") => true,
        Some(a) if a.starts_with("chrome-extension://") => true,
        Some(a) if a.to_ascii_lowercase().ends_with(".json") => args.get(1).is_some_and(|id| id.contains('@') || id.starts_with('{')),
        _ => false,
    }
}

fn read_message(input: &mut impl Read) -> Option<Value> {
    let mut len = [0u8; 4];
    input.read_exact(&mut len).ok()?;
    let n = u32::from_le_bytes(len) as usize;
    // (the browser sends at most 4 GB; anything over 1 MB is not one of ours)
    if n > 1 << 20 {
        return None;
    }
    let mut buf = vec![0u8; n];
    input.read_exact(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

fn write_message(out: &mut impl Write, v: &Value) {
    let bytes = serde_json::to_vec(v).unwrap_or_default();
    let _ = out.write_all(&(bytes.len() as u32).to_le_bytes());
    let _ = out.write_all(&bytes);
    let _ = out.flush();
}

/// A JSON-RPC call to the running program.
pub fn call(port: u16, token: &str, method: &str, mut params: Vec<Value>) -> Result<Value, String> {
    params.insert(0, json!(format!("token:{token}")));
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).http_status_as_error(false).build().into();
    let text = agent
        .post(&format!("http://127.0.0.1:{port}/jsonrpc"))
        .header("Content-Type", "application/json")
        .send(body)
        .map_err(|e| e.to_string())?
        .into_body()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    match v.get("error") {
        Some(e) => Err(e.get("message").and_then(Value::as_str).unwrap_or("error").to_string()),
        None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
    }
}

fn running(data: &Path) -> Option<(u16, String)> {
    let v: Value = serde_json::from_slice(&std::fs::read(data.join("rpc.json")).ok()?).ok()?;
    let port = u16::try_from(v.get("port")?.as_u64()?).ok()?;
    let token = v.get("token")?.as_str()?.to_string();
    call(port, &token, "aria2.getVersion", vec![]).ok().map(|_| (port, token))
}

/// The running program, started first when it is not running.
pub fn connect(p: &Places) -> Result<(u16, String), String> {
    // (one that runs with another folder is the user's MoonGet all the same)
    if let Some(r) = running(&p.data).or_else(|| crate::alone::at(&p.data).and_then(|d| running(&d))) {
        return Ok(r);
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let _ = std::fs::create_dir_all(&p.data);
    let _ = std::fs::remove_file(p.data.join("rpc.json"));
    let start = |breakaway: bool| {
        let mut cmd = std::process::Command::new(&exe);
        cmd.arg("serve").arg("--data").arg(&p.data).arg("--downloads").arg(&p.downloads);
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // its own process, apart from the browser's (it goes on when the browser closes); no console
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
            cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS | if breakaway { CREATE_BREAKAWAY_FROM_JOB } else { 0 });
        }
        #[cfg(not(windows))]
        let _ = breakaway;
        cmd.spawn()
    };
    // A job that does not allow leaving it (the one a double-clicked .torrent was started in, on a fresh Windows 11) refuses
    // the breakaway with "Access is denied" (os error 5), and the download never began: the engine then starts inside that job.
    if let Err(e) = start(true) {
        if e.raw_os_error() != Some(5) {
            return Err(e.to_string());
        }
        start(false).map_err(|e| e.to_string())?;
    }
    let until = Instant::now() + Duration::from_secs(15);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(150));
        if let Some(r) = running(&p.data) {
            return Ok(r);
        }
    }
    Err("MoonGet did not start".into())
}

/// What the extension may hand over: a web link, or a magnet link (from the right-click menu).
fn is_addable(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://") || url.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("magnet:"))
}

/// MoonFiles shows a download as a card of its Status Center (a running one takes the message to its window).
pub fn show_in_moonfiles(p: &Places, gid: &str) {
    let Some(rf) = &p.moonfiles else { return };
    start(rf, &format!("--hd-follow={gid}"));
}

/// Opens the downloads page of MoonFiles: the one named by MoonFiles itself, listed with the FoolMoon apps, or installed beside
/// this program. False when there is none.
pub fn open_downloads(p: &Places) -> bool {
    let listed = || foolmoon_core::apps::find("moonfiles").map(|a| PathBuf::from(a.exe));
    let beside = || Some(std::env::current_exe().ok()?.parent()?.parent()?.join("MoonFiles").join("moonfiles.exe"));
    let exe = p.moonfiles.clone().or_else(|| listed().filter(|e| e.is_file())).or_else(|| beside().filter(|e| e.is_file()));
    exe.is_some_and(|e| start(&e, "--downloads"))
}

fn start(exe: &Path, arg: &str) -> bool {
    let mut cmd = std::process::Command::new(exe);
    cmd.arg(arg);
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | 0x0000_0008 | 0x0100_0000);
    }
    cmd.spawn().is_ok()
}

/// Waits until the file really comes: the browser keeps its own download until then. One that fails, or for which nothing answers, is
/// the browser's again. (Chrome waits 15 s for the extension's word.)
fn comes(port: u16, token: &str, gid: &Value) -> Result<(), String> {
    let until = Instant::now() + Duration::from_secs(8);
    loop {
        let s = call(port, token, "aria2.tellStatus", vec![gid.clone()])?;
        let done = s["completedLength"].as_str().and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
        match s["status"].as_str() {
            Some("error" | "removed") => return Err(s["errorMessage"].as_str().unwrap_or("it did not come").into()),
            Some("active") if done == 0 => {}
            _ => return Ok(()),
        }
        if Instant::now() > until {
            // (slow is not lost: a server may think for a while)
            return if s["hdWaiting"] == true { Err("the server does not answer MoonGet".into()) } else { Ok(()) };
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

fn add(p: &Places, msg: &Value) -> Value {
    let Some(url) = msg.get("url").and_then(Value::as_str).filter(|u| is_addable(u)) else {
        return json!({ "ok": false, "error": "no http, https or magnet link" });
    };
    let (port, token) = match connect(p) {
        Ok(r) => r,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let mut headers = Vec::new();
    if let Some(c) = msg.get("cookie").and_then(Value::as_str).filter(|c| !c.is_empty()) {
        headers.push(json!(format!("Cookie: {c}")));
    }
    if let Some(ua) = msg.get("userAgent").and_then(Value::as_str).filter(|u| !u.is_empty()) {
        headers.push(json!(format!("User-Agent: {ua}")));
    }
    // (a folder the user chose in the browser for this one; anything but a whole path to a folder that is there is not taken)
    let chosen = msg.get("dir").and_then(Value::as_str).map(PathBuf::from).filter(|d| d.is_absolute() && d.is_dir());
    if msg.get("dir").is_some_and(|d| !d.is_null()) && chosen.is_none() {
        return json!({ "ok": false, "error": "no such folder" });
    }
    let mut options = json!({ "dir": chosen.as_ref().unwrap_or(&p.downloads).display().to_string(), "header": headers });
    if let Some(n) = msg.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) {
        options["out"] = json!(n);
    }
    if let Some(r) = msg.get("referer").and_then(Value::as_str).filter(|r| !r.is_empty()) {
        options["referer"] = json!(r);
    }
    if let Some(f) = msg.get("finalUrl").and_then(Value::as_str).filter(|f| *f != url) {
        options["hd-fallback-uri"] = json!(f);
    }
    if msg.get("private") == Some(&Value::Bool(true)) {
        options["hd-private"] = json!("true");
    }
    match call(port, &token, "aria2.addUri", vec![json!([url]), options]) {
        Ok(gid) => {
            if msg.get("wait") == Some(&Value::Bool(true))
                && let Err(e) = comes(port, &token, &gid)
            {
                let _ = call(port, &token, "aria2.remove", vec![gid.clone()]);
                std::thread::sleep(Duration::from_millis(300));
                let _ = call(port, &token, "aria2.removeDownloadResult", vec![gid]);
                return json!({ "ok": false, "error": e });
            }
            if let Some(g) = gid.as_str() {
                show_in_moonfiles(p, g);
            }
            json!({ "ok": true, "gid": gid })
        }
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

/// How the downloads the browser gave before are doing. A MoonGet that does not run is not started for it.
fn list(p: &Places, msg: &Value) -> Value {
    let gids: Vec<&Value> = msg["gids"].as_array().map(|a| a.iter().filter(|g| g.is_string()).take(200).collect()).unwrap_or_default();
    let Some((port, token)) = running(&p.data).or_else(|| crate::alone::at(&p.data).and_then(|d| running(&d))) else {
        return json!({ "ok": true, "asleep": true, "items": [] });
    };
    let limit = call(port, &token, "aria2.getGlobalOption", vec![]).ok().and_then(|o| o["max-overall-download-limit"].as_str()?.parse::<u64>().ok());
    let items: Vec<Value> = gids.into_iter().filter_map(|g| call(port, &token, "aria2.tellStatus", vec![g.clone()]).ok()).map(|s| item(&s)).collect();
    json!({ "ok": true, "limit": limit.unwrap_or(0), "items": items })
}

/// One download as the browser is told of it. Pure.
fn item(s: &Value) -> Value {
    let n = |k: &str| s[k].as_str().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let path = s["files"][0]["path"].as_str().unwrap_or_default();
    json!({ "gid": s["gid"], "status": s["status"], "path": path, "name": Path::new(path).file_name().map(|f| f.to_string_lossy()).unwrap_or_default(),
        "total": n("totalLength"), "done": n("completedLength"), "speed": n("downloadSpeed"), "waiting": s["hdWaiting"] == true, "error": s["errorMessage"] })
}

fn change(p: &Places, kind: &str, msg: &Value) -> Result<(), String> {
    let (method, params) = match kind {
        "limit" => ("aria2.changeGlobalOption", vec![json!({ "max-overall-download-limit": msg["speed"].as_u64().ok_or("no speed")? })]),
        _ => {
            let method = match msg["act"].as_str() {
                Some("pause") => "aria2.pause",
                Some("resume") => "aria2.unpause",
                Some("cancel") => "aria2.remove",
                Some("forget") => "aria2.removeDownloadResult",
                _ => return Err("unknown act".into()),
            };
            (method, vec![json!(msg["gid"].as_str().ok_or("no gid")?)])
        }
    };
    let (port, token) = connect(p)?;
    call(port, &token, method, params).map(|_| ())
}

/// Answers the browser's messages until it closes the pipe.
pub fn run() {
    let p = places();
    let (mut input, mut out) = (std::io::stdin().lock(), std::io::stdout().lock());
    while let Some(msg) = read_message(&mut input) {
        let reply = match msg.get("type").and_then(Value::as_str) {
            Some("ping") => json!({ "ok": true, "version": env!("CARGO_PKG_VERSION"), "can": ["dir", "list"] }),
            Some("add") => add(&p, &msg),
            Some("list") => list(&p, &msg),
            Some(kind @ ("do" | "limit")) => change(&p, kind, &msg).map_or_else(|e| json!({ "ok": false, "error": e }), |()| json!({ "ok": true })),
            _ => json!({ "ok": false, "error": "unknown message" }),
        };
        write_message(&mut out, &reply);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browsers_start_the_host_in_their_own_ways() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<String>>();
        assert!(is_native_host(&a(&["--native-host"])));
        assert!(is_native_host(&a(&["chrome-extension://nnahiokdnajpahfljmlmknnpodcjebeo/", "--parent-window=0"])));
        // Firefox: the manifest's path, then the extension's id (an address or a braced id)
        assert!(is_native_host(&a(&["C:/Program Files/HD/native-host-firefox.json", "moonget@foolmoon"])));
        assert!(is_native_host(&a(&["C:/x/native-host-firefox.json", "{8f8d3c2a-0000-4000-8000-000000000000}"])));
        assert!(!is_native_host(&a(&[])));
        assert!(!is_native_host(&a(&["serve"])));
        assert!(!is_native_host(&a(&["continue", "x.hdpart.json"])));
        assert!(!is_native_host(&a(&["x.hdpart.json"])), "a json file alone is not a browser asking");
        assert!(!is_native_host(&a(&["magnet:?xt=urn:btih:abc"])));
    }

    #[test]
    fn web_and_magnet_links_may_be_added() {
        assert!(is_addable("https://example.com/a.zip") && is_addable("http://example.com/a") && is_addable("magnet:?xt=urn:btih:abc") && is_addable("MAGNET:?xt=urn:btih:abc"));
        assert!(!is_addable("file:///C:/a.zip") && !is_addable("javascript:alert(1)") && !is_addable("blob:https://x/1") && !is_addable("magnet") && !is_addable(""));
    }

    #[test]
    fn messages_are_framed_by_their_length() {
        let mut buf = Vec::new();
        write_message(&mut buf, &json!({ "type": "ping" }));
        assert_eq!(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize, buf.len() - 4);
        let back = read_message(&mut std::io::Cursor::new(buf)).unwrap();
        assert_eq!(back["type"], "ping");
        // too long a frame is refused
        let mut big = (2u32 << 20).to_le_bytes().to_vec();
        big.extend(vec![b' '; 10]);
        assert!(read_message(&mut std::io::Cursor::new(big)).is_none());
    }
}
