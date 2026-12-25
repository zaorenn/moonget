//! The folder the apps share, `%APPDATA%\FoolMoon\shared`, and reading and writing in it.

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// `%APPDATA%\FoolMoon\shared`. `FOOLMOON_SHARED` names another folder, for tests and for trying an
/// app out without touching the real one; a build under development has one of its own anyway.
pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("FOOLMOON_SHARED").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    if cfg!(debug_assertions) {
        return std::env::temp_dir().join("FoolMoon-dev").join("shared");
    }
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("FoolMoon").join("shared")
}

pub fn path(name: &str) -> PathBuf {
    dir().join(name)
}

/// Milliseconds since 1970.
pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Reads JSON as Windows programs write it: Notepad and PowerShell put three bytes in front.
pub fn parse<T: DeserializeOwned>(bytes: &[u8]) -> Option<T> {
    serde_json::from_slice(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)).ok()
}

/// A file's content; `None` when there is no such file. One that another program holds for a moment (an antivirus, a backup, one of ours) is
/// asked for again for up to a second: "cannot be read just now" is not "there is none", which would let the next save wipe it.
pub fn slurp(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut wait = 10;
    loop {
        match std::fs::read(path) {
            Ok(b) => return Ok(Some(b)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) if wait > 400 || path.is_dir() => return Err(e),
            Err(_) => {
                std::thread::sleep(Duration::from_millis(wait));
                wait *= 2;
            }
        }
    }
}

pub fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    parse(&slurp(path).ok()??)
}

/// Writes the whole file at once: whoever reads it sees the old one or the new one, never a part.
/// Another app may be reading it just then, which Windows answers with "in use"; that is waited out.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.{}-{}.tmp", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    let put = || {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        let mut left = 12;
        loop {
            match std::fs::rename(&tmp, path) {
                Err(e) if left > 0 && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                    left -= 1;
                    std::thread::sleep(Duration::from_millis(15));
                }
                r => return r,
            }
        }
    };
    let r = put();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// Changes a file of named values that several apps write: reads it, lets `change` edit it and
/// writes it back, with every other FoolMoon app kept out meanwhile. Without that, two apps starting
/// together both read the old file and the second one's answer wipes out the first one's.
/// `change` returns false when there is nothing to write.
pub fn update(path: &Path, change: impl FnOnce(&mut Map<String, Value>) -> bool) -> io::Result<()> {
    let _alone = lock(path);
    // what cannot be read now is not written over; what is there but broken goes aside first
    let mut map = match slurp(path)? {
        None => Map::new(),
        Some(b) => match parse::<Map<String, Value>>(&b) {
            Some(m) => m,
            None => {
                if !b.iter().all(|c| c.is_ascii_whitespace() || *c == 0) {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    std::fs::rename(path, path.with_file_name(format!("{name}.broken-{}", now_ms())))?;
                }
                Map::new()
            }
        },
    };
    if !change(&mut map) {
        return Ok(());
    }
    write(path, &serde_json::to_vec_pretty(&map)?)
}

/// A yes or no the apps share (`system.json`), such as which of them answers the Win key.
pub fn flag(name: &str) -> Option<bool> {
    read::<Map<String, Value>>(&path("system.json"))?.get(name)?.as_bool()
}

pub fn set_flag(name: &str, on: bool) -> io::Result<()> {
    update(&path("system.json"), |m| m.insert(name.into(), on.into()) != Some(on.into()))
}

/// Held while a shared file is being changed.
struct Lock(#[cfg(windows)] windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
fn lock(path: &Path) -> Lock {
    use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
    // the same file has the same name in every app, whatever the case it was written in
    let key: String = path.to_string_lossy().to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    let name = crate::system::wide(&format!("Local\\FoolMoon.{}", &key[key.char_indices().rev().nth(180).map_or(0, |x| x.0)..]));
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if !h.is_null() {
            // an app stuck in there must not stop the others for good
            WaitForSingleObject(h, 3000);
        }
        Lock(h)
    }
}
#[cfg(windows)]
impl Drop for Lock {
    fn drop(&mut self) {
        use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::ReleaseMutex};
        if !self.0.is_null() {
            unsafe {
                ReleaseMutex(self.0);
                CloseHandle(self.0);
            }
        }
    }
}
#[cfg(not(windows))]
fn lock(_: &Path) -> Lock {
    Lock()
}

/// Calls `changed` whenever one of the shared files named is written. The thread sleeps inside
/// Windows until something happens in the folder, so watching costs nothing. Ends when dropped.
pub struct Watch {
    #[cfg(windows)]
    stop: Event,
}

#[cfg(windows)]
struct Event(windows_sys::Win32::Foundation::HANDLE);
#[cfg(windows)]
unsafe impl Send for Event {}
#[cfg(windows)]
unsafe impl Sync for Event {}

#[cfg(windows)]
impl Drop for Watch {
    fn drop(&mut self) {
        // the thread closes the event once it has seen it
        unsafe { windows_sys::Win32::System::Threading::SetEvent(self.stop.0) };
    }
}

#[cfg(windows)]
pub fn watch(names: &[&str], changed: impl FnMut(&str) + Send + 'static) -> io::Result<Watch> {
    watch_in(&dir(), names, changed)
}

/// The same for files in another folder.
#[cfg(windows)]
pub fn watch_in(dir: &Path, names: &[&str], mut changed: impl FnMut(&str) + Send + 'static) -> io::Result<Watch> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
    use windows_sys::Win32::Storage::FileSystem::{FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE};
    use windows_sys::Win32::System::Threading::{CreateEventW, WaitForMultipleObjects, WaitForSingleObject, INFINITE};
    std::fs::create_dir_all(dir)?;
    // a program with a look of its own hears of it as of `theme.json`
    let mut names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    let mut files: Vec<PathBuf> = names.iter().map(|n| dir.join(n)).collect();
    if let Some(own) = names.iter().any(|n| n.as_str() == crate::theme::Theme::FILE).then(crate::theme::own_file).flatten() {
        files.push(dir.join(own));
        names.push(crate::theme::Theme::FILE.to_string());
    }
    let stamp = |p: &PathBuf| std::fs::metadata(p).ok().map(|m| (m.modified().ok(), m.len()));
    let mut seen: Vec<_> = files.iter().map(stamp).collect();
    let w = crate::system::wide(&dir.to_string_lossy());
    let (stop, find) = unsafe { (CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()), FindFirstChangeNotificationW(w.as_ptr(), 0, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE)) };
    if stop.is_null() || find == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let both = (Event(stop), Event(find));
    std::thread::Builder::new().name("foolmoon-shared".into()).stack_size(256 * 1024).spawn(move || {
        let both = both;
        let hs = [both.0 .0, both.1 .0];
        unsafe {
            loop {
                if WaitForMultipleObjects(2, hs.as_ptr(), 0, INFINITE) != WAIT_OBJECT_0 + 1 {
                    break;
                }
                // a file being saved changes a few times in a row
                if WaitForSingleObject(hs[0], 40) == WAIT_OBJECT_0 {
                    break;
                }
                FindNextChangeNotification(hs[1]);
                for (i, f) in files.iter().enumerate() {
                    let s = stamp(f);
                    if s != seen[i] {
                        seen[i] = s;
                        changed(&names[i]);
                    }
                }
            }
            FindCloseChangeNotification(hs[1]);
            CloseHandle(hs[0]);
        }
    })?;
    Ok(Watch { stop: Event(stop) })
}

#[cfg(not(windows))]
pub fn watch(_: &[&str], _: impl FnMut(&str) + Send + 'static) -> io::Result<Watch> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(not(windows))]
pub fn watch_in(_: &Path, _: &[&str], _: impl FnMut(&str) + Send + 'static) -> io::Result<Watch> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Tests that point the shared folder somewhere of their own (`FOOLMOON_SHARED`) take turns: it is one for the whole process.
#[cfg(test)]
pub(crate) mod tests_env {
    pub fn lock() -> std::sync::MutexGuard<'static, ()> {
        static L: std::sync::Mutex<()> = std::sync::Mutex::new(());
        L.lock().unwrap_or_else(|e| e.into_inner())
    }
}
