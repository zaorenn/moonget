//! Which FoolMoon apps are on this PC (`apps.json`). Each app writes itself down when it starts;
//! the launcher shows the list, and the apps find each other through it.

use crate::shared;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct App {
    pub name: String,
    pub exe: String,
    pub version: String,
    /// The pipe it answers on, if it does.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pipe: String,
    pub updated_at: u64,
    /// Whatever else it said about itself.
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

fn file() -> PathBuf {
    shared::path("apps.json")
}

/// Puts this program into the list, or brings its entry up to date. Nothing is written when the
/// entry is already right: starting an app should not wake the disk.
pub fn register(id: &str, name: &str, version: &str, pipe: &str) -> std::io::Result<()> {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    if find(id).is_some_and(|a| passing(&exe, &a.exe, &std::env::temp_dir())) {
        return Ok(());
    }
    put(id, App { name: name.into(), exe, version: version.into(), pipe: pipe.into(), ..App::default() })
}

/// Whether `exe` is only passing through: a copy started from the temporary folder never takes the place of the one that is
/// installed, or the others would look for the app where it is gone tomorrow. Pure.
fn passing(exe: &str, listed: &str, temp: &Path) -> bool {
    let low = |p: &str| p.replace('/', "\\").to_lowercase();
    let temp = low(&temp.display().to_string());
    let inside = |p: &str| !temp.is_empty() && low(p).starts_with(&temp);
    inside(exe) && !listed.is_empty() && !inside(listed)
}

pub fn put(id: &str, mut app: App) -> std::io::Result<()> {
    shared::update(&file(), |m| {
        let old = m.get(id).and_then(|v| serde_json::from_value::<App>(v.clone()).ok());
        if let Some(o) = &old {
            app.updated_at = o.updated_at;
            // (a note that a newer one is out is about the version it was written for)
            let moved = o.version != app.version;
            for (k, v) in o.more.iter().filter(|(k, _)| !(moved && *k == NEWER)) {
                app.more.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        if old.as_ref() == Some(&app) {
            return false;
        }
        app.updated_at = shared::now_ms();
        m.insert(id.into(), serde_json::to_value(&app).unwrap_or_default());
        true
    })
}

/// Takes an app that was uninstalled out of the list.
pub fn forget(id: &str) -> std::io::Result<()> {
    shared::update(&file(), |m| m.remove(id).is_some())
}

const NEWER: &str = "newer";

/// Notes beside an app that a newer version of it is out (`None`: that there is none). The launcher
/// looks for all of them in one go; the app reads it here and never asks the internet itself.
pub fn set_newer(id: &str, version: Option<&str>) -> std::io::Result<()> {
    shared::update(&file(), |m| {
        let Some(a) = m.get_mut(id).and_then(Value::as_object_mut) else { return false };
        let was = a.remove(NEWER);
        if let Some(v) = version {
            a.insert(NEWER.into(), v.into());
        }
        was.as_ref() != a.get(NEWER)
    })
}
/// The newer version noted for an app, unless it is the one that asks.
pub fn newer(id: &str, own: &str) -> Option<String> {
    let map = shared::read::<Map<String, Value>>(&file())?;
    map.get(id)?.get(NEWER)?.as_str().filter(|v| *v != own).map(str::to_owned)
}

/// Opens the launcher on its Apps page; false when there is no launcher here.
pub fn open_page() -> bool {
    #[cfg(windows)]
    if crate::call::tell(LAUNCHER, "apps") {
        return true;
    }
    find(LAUNCHER).is_some_and(|a| std::process::Command::new(a.exe).arg("--apps").spawn().is_ok())
}
pub const LAUNCHER: &str = "launcher";

/// The apps written down whose program is still there, by id. One broken entry does not hide the rest.
pub fn all() -> Vec<(String, App)> {
    let map = shared::read::<Map<String, Value>>(&file()).unwrap_or_default();
    map.into_iter().filter_map(|(id, v)| Some((id, serde_json::from_value::<App>(v).ok()?))).filter(|(_, a)| Path::new(&a.exe).is_file()).collect()
}

pub fn find(id: &str) -> Option<App> {
    all().into_iter().find(|(i, _)| i == id).map(|(_, a)| a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_in_the_temporary_folder_does_not_replace_the_installed_app() {
        let temp = Path::new(r"C:\Users\a\AppData\Local\Temp\");
        let (copy, own) = (r"C:\Users\A\AppData\Local\Temp\shots\mn.exe", r"C:\Users\a\AppData\Local\FoolMoon\MoonNotes\moonnotes-app.exe");
        assert!(passing(copy, own, temp));
        assert!(!passing(own, copy, temp)); // the installed one takes its place back
        assert!(!passing(own, own, temp));
        assert!(!passing(copy, "", temp)); // nothing listed: better than nothing
    }
}
