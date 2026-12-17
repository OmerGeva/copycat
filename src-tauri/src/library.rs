//! The Library window (everything Copycat keeps, in one place) and the
//! preferences it shows. Preferences live in a small plain JSON file next to
//! the encrypted history: they hold no clipboard content.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State, Theme};

use crate::history::EntryView;
use crate::{clipboard, publish, shots, AppState};

pub const LIBRARY: &str = "library";

/// Where new versions are published. Copycat never downloads anything itself:
/// Preferences opens this page in the browser.
const RELEASES: &str = "https://github.com/OmerGeva/copycat/releases/latest";

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Prefs {
    /// "system", "light" or "dark".
    pub theme: String,
    /// Days an unpinned screenshot is kept; `None` (null in the file) keeps
    /// it until it is deleted. One of `KEEP_DAYS`.
    pub keep_screenshots_days: Option<u32>,
}

/// The choices for how long screenshots are kept, in days (`None`: forever).
const KEEP_DAYS: [Option<u32>; 5] = [Some(1), Some(7), Some(30), Some(365), None];

impl Default for Prefs {
    fn default() -> Self {
        Prefs { theme: "system".into(), keep_screenshots_days: Some(30) }
    }
}

impl Prefs {
    fn window_theme(&self) -> Option<Theme> {
        match self.theme.as_str() {
            "light" => Some(Theme::Light),
            "dark" => Some(Theme::Dark),
            _ => None, // follow macOS
        }
    }
}

#[derive(Default)]
pub struct Library {
    pub prefs: Mutex<Prefs>,
}

fn prefs_path(app: &AppHandle) -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support").join(&app.config().identifier).join("preferences.json"))
}

/// Reads the saved preferences (defaults if there are none) and applies them.
pub fn load(app: &AppHandle) {
    let prefs = prefs_path(app)
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<Prefs>(&b).ok())
        .unwrap_or_default();
    apply(app, &prefs);
    *app.state::<Library>().prefs.lock().unwrap() = prefs;
}

/// Every Copycat window follows the theme; the pages read it through
/// `prefers-color-scheme`, so the native material and the CSS always agree.
fn apply(app: &AppHandle, prefs: &Prefs) {
    let theme = prefs.window_theme();
    for (_, w) in app.webview_windows() {
        let _ = w.set_theme(theme);
    }
}

#[derive(Clone, Serialize)]
pub struct LibraryData {
    clips: Vec<EntryView>,
    shots: Vec<EntryView>,
    prefs: Prefs,
    version: String,
    /// Bytes the saved screenshots take on disk (`None`: nothing is saved).
    shots_disk: Option<u64>,
}

pub(crate) fn data(app: &AppHandle) -> LibraryData {
    LibraryData {
        clips: app.state::<AppState>().views(),
        shots: shots::views(app),
        prefs: app.state::<Library>().prefs.lock().unwrap().clone(),
        version: app.package_info().version.to_string(),
        shots_disk: shots::disk_size(app),
    }
}

/// Tells an open Library that something it shows changed.
pub fn refresh(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LIBRARY) {
        if w.is_visible().unwrap_or(false) {
            let _ = w.emit("library", data(app));
        }
    }
}

pub fn open(app: &AppHandle) {
    let Some(w) = app.get_webview_window(LIBRARY) else { return };
    let _ = w.emit("library", data(app));
    show(app);
}

/// Shows the Library window as it is, with a Dock icon while it is open.
pub fn show(app: &AppHandle) {
    let Some(w) = app.get_webview_window(LIBRARY) else { return };
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    if !w.is_visible().unwrap_or(false) {
        let _ = w.center();
    }
    let _ = w.show();
    let _ = w.set_focus();
}

/// Closing the Library only hides it; Copycat goes back to the menu bar.
pub fn window_closed(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LIBRARY) {
        let _ = w.hide();
    }
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
}

// ---------- commands (sync = main thread) ----------

/// The Library's Take Screenshot button: same as ⇧⌘4.
#[tauri::command]
pub fn take_screenshot(app: AppHandle) {
    shots::start(&app);
}

/// From the ⇧⌘V menu (⌘L).
#[tauri::command]
pub fn open_library(app: AppHandle) {
    crate::hide_windows(&app);
    open(&app);
}

#[tauri::command]
pub fn library_data(app: AppHandle) -> LibraryData {
    data(&app)
}

/// Puts a clipboard item back on the clipboard, without pasting it anywhere.
#[tauri::command]
pub fn copy_entry(id: u64, app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let content = {
        let mut history = state.history.lock().unwrap();
        let content = history.get(id).map(|e| e.content.clone()).ok_or("That item is no longer in the history.")?;
        history.promote(id);
        content
    };
    let change = clipboard::write(&content);
    state.own_change.store(change, Ordering::SeqCst);
    publish(&app);
    Ok(())
}

#[tauri::command]
pub fn set_theme(theme: String, app: AppHandle, lib: State<Library>) -> Result<(), String> {
    if !["system", "light", "dark"].contains(&theme.as_str()) {
        return Err(format!("Unknown theme {theme:?}."));
    }
    let prefs = {
        let mut prefs = lib.prefs.lock().unwrap();
        prefs.theme = theme;
        prefs.clone()
    };
    apply(&app, &prefs);
    save_prefs(&app, &prefs)
}

/// How long unpinned screenshots are kept (`None`: until deleted). Older
/// ones are deleted at once; returns how many were.
#[tauri::command]
pub fn set_keep_screenshots(days: Option<u32>, app: AppHandle, lib: State<Library>) -> Result<usize, String> {
    if !KEEP_DAYS.contains(&days) {
        return Err(format!("Screenshots cannot be kept for {days:?} days."));
    }
    let prefs = {
        let mut prefs = lib.prefs.lock().unwrap();
        prefs.keep_screenshots_days = days;
        prefs.clone()
    };
    save_prefs(&app, &prefs)?;
    let gone = shots::expire(&app);
    refresh(&app);
    Ok(gone)
}

fn save_prefs(app: &AppHandle, prefs: &Prefs) -> Result<(), String> {
    let path = prefs_path(app).ok_or("No home folder.")?;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let json = serde_json::to_vec_pretty(prefs).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| format!("Could not save preferences: {e}"))
}

/// Opens the latest release on GitHub in the default browser.
#[tauri::command]
pub fn open_releases() -> Result<(), String> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSString, NSURL};
    let url = NSURL::URLWithString(&NSString::from_str(RELEASES)).ok_or("The releases address is not valid.")?;
    if NSWorkspace::sharedWorkspace().openURL(&url) {
        Ok(())
    } else {
        Err("Could not open the releases page.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_default_to_the_system_theme_and_read_old_files() {
        assert_eq!(Prefs::default().theme, "system");
        let p: Prefs = serde_json::from_str("{}").unwrap();
        assert_eq!(p, Prefs::default());
        let theme = |t: &str| Prefs { theme: t.into(), ..Prefs::default() }.window_theme();
        assert_eq!(theme("dark"), Some(Theme::Dark));
        assert_eq!(theme("system"), None);
    }

    #[test]
    fn screenshots_are_kept_30_days_unless_chosen_and_null_means_forever() {
        // A file from before this setting existed keeps screenshots 30 days.
        let old: Prefs = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(old.keep_screenshots_days, Some(30));
        let forever: Prefs = serde_json::from_str(r#"{"keep_screenshots_days":null}"#).unwrap();
        assert_eq!(forever.keep_screenshots_days, None);
        let saved = serde_json::to_string(&forever).unwrap();
        assert_eq!(serde_json::from_str::<Prefs>(&saved).unwrap(), forever, "forever survives a save");
    }
}
