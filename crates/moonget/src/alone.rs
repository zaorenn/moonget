//! One MoonGet for each user, whichever app starts it and whichever folder it names: two would each keep half of the downloads and
//! write over each other's lists. The one that runs holds a file nobody else can open, and says in it where its `rpc.json` is.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn place() -> PathBuf {
    foolmoon_core::shared::path("moonget.lock")
}
fn told() -> PathBuf {
    foolmoon_core::shared::path("moonget.at")
}

/// One a test started in a passing folder keeps to itself.
fn passing(data: &Path) -> bool {
    std::env::var_os("FOOLMOON_SHARED").is_none() && data.starts_with(std::env::temp_dir())
}

/// For as long as this lives no other MoonGet serves.
pub struct Alone(#[allow(dead_code)] Option<File>, #[allow(dead_code)] File);

fn hold(f: &Path) -> Option<File> {
    let _ = f.parent().map(std::fs::create_dir_all);
    OpenOptions::new().create(true).truncate(false).write(true).share_mode(0).open(f).ok()
}

/// Takes the place, or `None` when another MoonGet has it. One that is just ending is waited for.
pub fn take(data: &Path) -> Option<Alone> {
    for i in 0..15 {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(100));
        }
        let all = if passing(data) { None } else { hold(&place()) };
        if all.is_none() && !passing(data) {
            continue;
        }
        let Some(mut own) = hold(&data.join("moonget.lock")) else { continue };
        let _ = own.write_all(b"MoonGet");
        if passing(data) {
            return Some(Alone(all, own));
        }
        let _ = foolmoon_core::shared::write(&told(), data.to_string_lossy().as_bytes());
        return Some(Alone(all, own));
    }
    None
}

/// The folder of the MoonGet that runs (or ran last), for one who knows of it in `data`.
pub fn at(data: &Path) -> Option<PathBuf> {
    if passing(data) {
        return None;
    }
    let b = foolmoon_core::shared::slurp(&told()).ok()??;
    String::from_utf8(b).ok().map(PathBuf::from).filter(|p| p.is_absolute())
}

/// Another one runs: an app that looks for it in `data` finds that one's address there.
pub fn point(data: &Path) {
    for _ in 0..100 {
        let other = at(data);
        if other.as_deref() == Some(data) {
            return;
        }
        if let Some(bytes) = other.and_then(|a| std::fs::read(a.join("rpc.json")).ok()) {
            let _ = foolmoon_core::shared::write(&data.join("rpc.json"), &bytes);
            return;
        }
        // (it may just be starting)
        std::thread::sleep(Duration::from_millis(100));
    }
}
