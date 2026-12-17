// Hide the console window on Windows release builds (harmless on macOS).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod clipboard;
mod history;
mod icons;
mod library;
mod perf;
mod thumbs;
mod ocr;
mod panel;
mod paste;
mod screen;
mod shots;
mod store;

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use history::{EntryView, History};
use objc2::MainThreadMarker;
use screen::Rect;
use serde::Serialize;
use tauri::http::Response;
use tauri::image::Image as TrayImage;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, State, WindowEvent};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

const MAX_ENTRIES: usize = 200;
const MAX_IMAGES: usize = 30;
const POLL_EVERY: Duration = Duration::from_millis(250);

/// The menu that opens at the pointer.
pub(crate) const MENU: &str = "panel";
/// The full-text panel beside the selected row. Display only: clicks pass through.
const PREVIEW: &str = "preview";

const MENU_WIDTH: f64 = 320.0;
const MENU_MAX_HEIGHT: f64 = 520.0;
const PREVIEW_WIDTH: f64 = 320.0;
/// Focus loss within this long after opening is ignored.
const SETTLE: Duration = Duration::from_millis(250);
/// How often an open menu checks where the pointer is (~120 Hz).
const FOLLOW_EVERY: Duration = Duration::from_millis(8);
/// The history is written this long after the last change.
const SAVE_AFTER: Duration = Duration::from_millis(500);

/// Where things are on screen while the menu is open (logical points).
struct Layout {
    /// The pointer the menu was last placed beside.
    pointer: (f64, f64),
    area: Rect,
    menu: Rect,
    /// Latest content height the menu reported, kept while hidden so the
    /// next open is placed at the right size straight away.
    menu_height: f64,
    /// Top of the selected row inside the menu, for the full-text panel.
    row_top: f64,
    /// Height of the full-text panel, so it can move with the menu.
    preview_height: f64,
}

struct AppState {
    history: Mutex<History>,
    layout: Mutex<Layout>,
    /// Pasteboard change count of Copycat's own last write.
    own_change: AtomicIsize,
    /// When the menu last opened; focus changes right after opening are
    /// macOS settling, not the user clicking away.
    opened_at: Mutex<Instant>,
    /// Bumped on every open and close; a follow loop stops as soon as it no
    /// longer matches the open it started for.
    open_gen: AtomicU64,
    /// A pointer-follow move is already waiting on the main thread.
    follow_queued: AtomicBool,
    /// The history on disk; `None` when the Keychain refused (nothing saved).
    store: Arc<Mutex<Option<store::Store>>>,
    /// Asks the saver thread to write the history soon.
    save_soon: Mutex<Option<Sender<()>>>,
    /// The saved history has been read (or could not be): until then the
    /// menu says it is opening the history instead of looking empty.
    loaded: AtomicBool,
    /// The pasteboard change count already looked at. The poll and the
    /// menu (as it opens) both take in new copies; this keeps it to once.
    seen_change: Mutex<isize>,
}

impl AppState {
    fn views(&self) -> Vec<EntryView> {
        self.history.lock().unwrap().views()
    }
}

#[derive(Clone, Serialize)]
struct Shown {
    /// False when macOS has not granted Accessibility, so paste would fail.
    can_paste: bool,
}

/// Every change to the history goes through here: the menu gets the new
/// list, and the saver writes it to disk shortly after.
fn publish(app: &AppHandle) {
    let state = app.state::<AppState>();
    let _ = app.emit_to(MENU, "history", state.views());
    library::refresh(app);
    let save_soon = state.save_soon.lock().unwrap().clone();
    if let Some(tx) = save_soon {
        let _ = tx.send(());
    }
}

/// Appends a line to ~/Library/Logs/Copycat.log (and stderr). Only app
/// events go here, never anything you copied.
pub(crate) fn log_line(line: &str) {
    use std::io::Write;
    eprintln!("copycat: {line}");
    let Some(home) = std::env::var_os("HOME") else { return };
    let path = std::path::PathBuf::from(home).join("Library/Logs/Copycat.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{} {line}", now());
    }
}

/// Writes the history now. Used by the saver thread and on Quit.
fn save_now(app: &AppHandle) {
    let state = app.state::<AppState>();
    let entries = state.history.lock().unwrap().entries().to_vec();
    let mut store = state.store.lock().unwrap();
    if let Some(store) = store.as_mut() {
        if let Err(e) = store.save(&entries) {
            eprintln!("copycat: could not save the history: {e}");
        }
    }
}

/// Opens the saved history and the saved screenshots, on a thread of its
/// own: reading the key from the Keychain takes seconds on some Macs, and
/// the menu and the shortcuts must not wait for it. Anything copied or
/// captured meanwhile is kept and ends up on top.
fn load_saved(app: &AppHandle) {
    let handle = app.clone();
    thread::spawn(move || {
        start_store(&handle);
        shots::load(&handle);
        log_line(&format!(
            "history ready {} ms after launch (Keychain {} ms)",
            perf::launched().elapsed().as_millis(),
            store::key_wait().as_millis(),
        ));
    });
}

/// Loads the saved history, then saves half a second after the last change,
/// on its own thread so the menu never waits on the disk.
fn start_store(app: &AppHandle) {
    let state = app.state::<AppState>();
    match store::Store::open(&app.config().identifier) {
        None => log_line("no Keychain key, so the history will not be saved"),
        Some(mut store) => {
            let t = Instant::now();
            let loaded = store.load();
            perf::note(&format!("history loaded from disk, {} entries", loaded.len()), t.elapsed());
            state.history.lock().unwrap().restore(loaded);
            thumbs::clear(); // restoring renumbers anything copied meanwhile
            // The benchmark reads the history but must never write it.
            if !perf::bench() {
                *state.store.lock().unwrap() = Some(store);
                let (tx, rx) = channel::<()>();
                *state.save_soon.lock().unwrap() = Some(tx);
                let handle = app.clone();
                thread::spawn(move || {
                    while rx.recv().is_ok() {
                        thread::sleep(SAVE_AFTER);
                        while rx.try_recv().is_ok() {} // fold a burst of changes into one write
                        save_now(&handle);
                    }
                });
            }
        }
    }
    state.loaded.store(true, Ordering::SeqCst);
    let _ = app.emit_to(MENU, "history-ready", ());
    publish(app);
}

// ---------- commands called by the panels (sync = main thread) ----------

#[tauri::command]
fn get_history(state: State<AppState>) -> Vec<EntryView> {
    state.views()
}

/// False for the first moments after launch, while the saved history is
/// still being read.
#[tauri::command]
fn history_loaded(state: State<AppState>) -> bool {
    state.loaded.load(Ordering::SeqCst)
}

#[tauri::command]
fn remove_entry(id: u64, app: AppHandle, state: State<AppState>) {
    state.history.lock().unwrap().remove(id);
    publish(&app);
}

#[tauri::command]
fn toggle_pin(id: u64, app: AppHandle, state: State<AppState>) {
    state.history.lock().unwrap().toggle_pin(id);
    publish(&app);
}

#[tauri::command]
fn hide_panel(app: AppHandle) {
    hide_and_return_focus(&app);
}

/// The menu reports its content height so the window hugs it. While open,
/// it is re-placed so a menu that opened upward keeps its bottom edge.
#[tauri::command]
fn resize_menu(height: f64, app: AppHandle, state: State<AppState>) {
    let height = height.clamp(60.0, MENU_MAX_HEIGHT);
    let Some(menu) = app.get_webview_window(MENU) else { return };
    let mut layout = state.layout.lock().unwrap();
    layout.menu_height = height;
    if menu.is_visible().unwrap_or(false) {
        let (x, y) = layout.pointer;
        layout.menu = screen::place_menu(x, y, MENU_WIDTH, height, PREVIEW_WIDTH, layout.area);
        let _ = menu.set_position(LogicalPosition::new(layout.menu.x, layout.menu.y));
    }
    let _ = menu.set_size(LogicalSize::new(MENU_WIDTH, height));
}

/// Sends the selected entry to the full-text panel. It renders, reports its
/// height (`resize_preview`), and only then is placed and shown.
#[tauri::command]
fn show_preview(id: u64, row_top: f64, app: AppHandle, state: State<AppState>) {
    let Some(preview) = app.get_webview_window(PREVIEW) else { return };
    let view = state.history.lock().unwrap().get(id).map(|e| e.view());
    match view {
        Some(v) => {
            state.layout.lock().unwrap().row_top = row_top;
            let _ = preview.emit("preview", v);
        }
        None => {
            let _ = preview.hide();
        }
    }
}

#[tauri::command]
fn resize_preview(height: f64, app: AppHandle, state: State<AppState>) {
    let (Some(menu), Some(preview)) = (app.get_webview_window(MENU), app.get_webview_window(PREVIEW))
    else {
        return;
    };
    if !menu.is_visible().unwrap_or(false) {
        return;
    }
    let mut layout = state.layout.lock().unwrap();
    layout.preview_height = height;
    let r = screen::place_preview(layout.menu, layout.pointer.0, layout.row_top, PREVIEW_WIDTH, height, layout.area);
    let _ = preview.set_size(LogicalSize::new(r.w, r.h));
    let _ = preview.set_position(LogicalPosition::new(r.x, r.y));
    // Never `show()`: that makes it the key window and the menu would lose
    // the keyboard (and close).
    if let Ok(ptr) = preview.ns_window() {
        // SAFETY: Tauri's live NSWindow; sync commands run on the main thread.
        unsafe { panel::show_passive(ptr) };
    }
}

#[tauri::command]
fn hide_preview(app: AppHandle) {
    if let Some(p) = app.get_webview_window(PREVIEW) {
        let _ = p.hide();
    }
}

/// Puts the entry on the clipboard, gives focus back to the app the user was
/// in, and presses ⌘V there as soon as that app is in front.
#[tauri::command]
fn paste_entry(id: u64, app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let content = {
        let mut history = state.history.lock().unwrap();
        let content = history
            .get(id)
            .map(|e| e.content.clone())
            .ok_or("That item is no longer in the history.")?;
        history.promote(id);
        content
    };
    let change = clipboard::write(&content);
    state.own_change.store(change, Ordering::SeqCst);
    publish(&app);

    if !paste::accessibility_trusted(true) {
        return Err(
            "Copied. To paste for you, Copycat needs Accessibility. In System Settings → \
             Privacy & Security → Accessibility, remove Copycat with −, add it again, and \
             turn it on."
                .into(),
        );
    }

    // The app you were typing in never stopped being active, so ⌘V can go
    // as soon as the menu stops taking the keyboard.
    hide_and_return_focus(&app);
    thread::spawn(|| {
        let me = std::process::id() as i32;
        let deadline = Instant::now() + Duration::from_millis(300);
        while clipboard::frontmost_pid() == Some(me) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(4)); // only if Copycat was somehow in front
        }
        thread::sleep(Duration::from_millis(10));
        paste::send_cmd_v();
    });
    Ok(())
}

// ---------- showing and hiding ----------

pub(crate) fn hide_windows(app: &AppHandle) {
    app.state::<AppState>().open_gen.fetch_add(1, Ordering::SeqCst); // stop following
    let mut hid = false;
    for label in [PREVIEW, MENU] {
        if let Some(w) = app.get_webview_window(label) {
            hid |= w.is_visible().unwrap_or(false);
            let _ = w.hide();
        }
    }
    if hid {
        // The menu resets its filter and selection while hidden, so the
        // next open shows instantly in its starting state.
        let _ = app.emit_to(MENU, "panel-hidden", ());
    }
}

/// The panels never activate Copycat, so hiding them hands the keyboard
/// straight back to the app in front.
fn hide_and_return_focus(app: &AppHandle) {
    hide_windows(app);
}

pub(crate) fn toggle_menu(app: &AppHandle) {
    match MainThreadMarker::new() {
        Some(mtm) => toggle_menu_on_main(app, mtm),
        None => {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Some(mtm) = MainThreadMarker::new() {
                    toggle_menu_on_main(&handle, mtm);
                }
            });
        }
    }
}

fn toggle_menu_on_main(app: &AppHandle, mtm: MainThreadMarker) {
    let Some(menu) = app.get_webview_window(MENU) else { return };
    let state = app.state::<AppState>();
    if menu.is_visible().unwrap_or(false) {
        // A repeat of the same key press must not close what just opened.
        if state.opened_at.lock().unwrap().elapsed() > SETTLE {
            hide_and_return_focus(app);
        }
        return;
    }
    // Whatever was copied a moment ago must already be in the list.
    take_in_clipboard(app);
    let gen = state.open_gen.fetch_add(1, Ordering::SeqCst) + 1;
    {
        let layout = state.layout.lock().unwrap();
        let _ = menu.set_size(LogicalSize::new(MENU_WIDTH, layout.menu_height));
    }
    place_at_pointer(app, mtm, true);
    *state.opened_at.lock().unwrap() = Instant::now();
    match menu.ns_window() {
        // SAFETY: Tauri's live NSWindow, on the main thread.
        Ok(ptr) => unsafe { panel::show_key(ptr) },
        Err(_) => {
            let _ = menu.show();
        }
    }
    let _ = menu.emit("panel-shown", Shown { can_paste: paste::accessibility_trusted(false) });
    follow_pointer(app.clone(), gen);
}

/// Puts the menu beside the pointer and the full-text panel beside the
/// menu. Does nothing when the pointer has not moved, unless `force`.
fn place_at_pointer(app: &AppHandle, mtm: MainThreadMarker, force: bool) {
    let Some(menu) = app.get_webview_window(MENU) else { return };
    let Some((x, y)) = screen::pointer(mtm) else { return };
    let state = app.state::<AppState>();
    let mut layout = state.layout.lock().unwrap();
    if !force && layout.pointer == (x, y) {
        return;
    }
    layout.pointer = (x, y);
    if let Some(area) = screen::area_at(mtm, x, y) {
        layout.area = area;
    }
    layout.menu = screen::place_menu(x, y, MENU_WIDTH, layout.menu_height, PREVIEW_WIDTH, layout.area);
    let _ = menu.set_position(LogicalPosition::new(layout.menu.x, layout.menu.y));

    if let Some(preview) = app.get_webview_window(PREVIEW) {
        if preview.is_visible().unwrap_or(false) {
            let r = screen::place_preview(
                layout.menu,
                layout.pointer.0,
                layout.row_top,
                PREVIEW_WIDTH,
                layout.preview_height,
                layout.area,
            );
            let _ = preview.set_position(LogicalPosition::new(r.x, r.y));
        }
    }
}

/// Keeps the menu beside the pointer while it is open, checking about 120
/// times a second. Stops when the menu closes (or reopens: new `gen`).
/// Never queues more than one move on the main thread at a time.
fn follow_pointer(app: AppHandle, gen: u64) {
    thread::spawn(move || loop {
        thread::sleep(FOLLOW_EVERY);
        let state = app.state::<AppState>();
        if state.open_gen.load(Ordering::SeqCst) != gen {
            return;
        }
        if state.follow_queued.swap(true, Ordering::SeqCst) {
            continue;
        }
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            handle.state::<AppState>().follow_queued.store(false, Ordering::SeqCst);
            if let Some(mtm) = MainThreadMarker::new() {
                place_at_pointer(&handle, mtm, false);
            }
        });
    });
}

// ---------- clipboard watcher ----------

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Takes in whatever is new on the clipboard since the last look. Reading
/// the change counter is a single cheap call; contents are read only when
/// it has moved.
fn take_in_clipboard(app: &AppHandle) {
    let state = app.state::<AppState>();
    let mut seen = state.seen_change.lock().unwrap();
    let count = clipboard::change_count();
    if count == *seen {
        return;
    }
    *seen = count;
    if count == state.own_change.load(Ordering::SeqCst) {
        return; // Copycat's own paste
    }
    let clipboard::Read::Content(content) = clipboard::read() else { return };
    let source = clipboard::frontmost_app();
    if clipboard::is_ignored_app(source.as_ref()) {
        return;
    }
    if state.history.lock().unwrap().push(content, source, now()) {
        publish(app);
    }
}

/// Looks at the clipboard four times a second; macOS has no change
/// notification. The menu also looks as it opens (`toggle_menu_on_main`),
/// so a copy is never missing from a menu opened right after it.
fn watch_clipboard(app: AppHandle) {
    // What is on the clipboard at launch was not copied while Copycat ran.
    *app.state::<AppState>().seen_change.lock().unwrap() = clipboard::change_count();
    thread::spawn(move || loop {
        thread::sleep(POLL_EVERY);
        take_in_clipboard(&app);
    });
}

/// Serves the panels, straight from memory with no base64 step:
/// `copycat://localhost/image/<entry id>` for copied images and
/// `copycat://localhost/icon/<bundle id>` for app icons and
/// `copycat://localhost/capture/<n>` for the frozen screen while capturing.
fn asset_response(app: &AppHandle, path: &str) -> Response<Vec<u8>> {
    // Copied images are never cached: nothing you copied should end up in a
    // cache on disk. App icons are
    // public and never change, so they may be.
    let found = if let Some(id) = path.strip_prefix("/image/") {
        let image = id.parse::<u64>().ok().and_then(|id| app.state::<AppState>().history.lock().unwrap().image(id));
        image.and_then(|i| Some((if i.uti == "public.png" { "image/png" } else { "image/tiff" }, i.bytes.get()?, "no-store")))
    } else if let Some(key) = path.strip_prefix("/thumb/") {
        // Small copies for lists and previews (thumbs.rs), not cached by
        // WebKit, like the full images. A screenshot's is also saved, sealed,
        // next to it (shots::preview); a copied image's never is.
        let small = if let Some(id) = key.strip_prefix("image/") {
            let full = || -> Option<Arc<Vec<u8>>> {
                let image = app.state::<AppState>().history.lock().unwrap().image(id.parse().ok()?);
                image?.bytes.get()
            };
            thumbs::get(key, full)
        } else {
            key.strip_prefix("shot/").and_then(|id| id.parse().ok()).and_then(|id| shots::preview(app, id))
        };
        small.map(|b| ("image/png", b, "no-store"))
    } else if let Some(id) = path.strip_prefix("/icon/") {
        icons::png(id).map(|b| ("image/png", b, "max-age=31536000, immutable"))
    } else if let Some(id) = path.strip_prefix("/shot/") {
        id.parse::<u64>().ok().and_then(|id| shots::image_soon(app, id)).map(|b| ("image/png", b, "no-store"))
    } else if let Some(n) = path.strip_prefix("/capture/") {
        let shots = app.state::<shots::Shots>();
        let current = shots.current.lock().unwrap();
        current
            .as_ref()
            .filter(|s| n.parse::<u64>().ok() == Some(s.n))
            .and_then(|s| s.preview.clone())
            .map(|b| ("image/jpeg", b, "no-store"))
    } else {
        None
    };
    match found {
        Some((kind, bytes, cache)) => Response::builder()
            .header("Content-Type", kind)
            .header("Cache-Control", cache)
            // The editor draws the picture on a canvas and exports it; WebKit
            // refuses that for a picture from another origin without this.
            .header("Access-Control-Allow-Origin", "*")
            .body(bytes.to_vec())
            .unwrap(),
        None => Response::builder().status(404).body(Vec::new()).unwrap(),
    }
}

pub(crate) fn history_is_loaded(app: &AppHandle) -> bool {
    app.state::<AppState>().loaded.load(Ordering::SeqCst)
}

/// Benchmark: what one history update costs to build and send.
pub(crate) fn bench_history(app: &AppHandle) {
    let state = app.state::<AppState>();
    perf::begin("history update (every copy does this)");
    let t = Instant::now();
    let views = state.views();
    perf::note(&format!("build {} views", views.len()), t.elapsed());
    let t = Instant::now();
    let json = serde_json::to_vec(&views).unwrap_or_default();
    perf::note(&format!("as JSON, {} KB", json.len() / 1024), t.elapsed());
    let t = Instant::now();
    let _ = app.emit_to(MENU, "history", views);
    perf::note("emit to the menu", t.elapsed());
    let t = Instant::now();
    let data = library::data(app);
    let json = serde_json::to_vec(&data).unwrap_or_default();
    perf::note(&format!("Library data, {} KB", json.len() / 1024), t.elapsed());
}

fn main() {
    perf::init();
    tauri::Builder::default()
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(AppState {
            history: Mutex::new(History::new(MAX_ENTRIES, MAX_IMAGES)),
            layout: Mutex::new(Layout {
                pointer: (0.0, 0.0),
                preview_height: 200.0,
                area: Rect { x: 0.0, y: 0.0, w: 1440.0, h: 900.0 },
                menu: Rect { x: 0.0, y: 0.0, w: MENU_WIDTH, h: 300.0 },
                menu_height: 300.0,
                row_top: 0.0,
            }),
            own_change: AtomicIsize::new(-1),
            opened_at: Mutex::new(Instant::now()),
            open_gen: AtomicU64::new(0),
            follow_queued: AtomicBool::new(false),
            store: Arc::new(Mutex::new(None)),
            save_soon: Mutex::new(None),
            loaded: AtomicBool::new(false),
            seen_change: Mutex::new(-1),
        })
        .manage(shots::Shots::default())
        .manage(library::Library::default())
        // Images are copied, decoded and scaled off the main thread, so a
        // big one never stalls the windows. App icons stay on the main
        // thread (AppKit renders them; cached after the first).
        .register_asynchronous_uri_scheme_protocol("copycat", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let path = request.uri().path().to_string();
            if path.starts_with("/icon/") {
                responder.respond(asset_response(&app, &path));
            } else {
                std::thread::spawn(move || responder.respond(asset_response(&app, &path)));
            }
        })
        .on_page_load(|webview, payload| {
            if payload.event() == tauri::webview::PageLoadEvent::Finished {
                perf::since_launch(&format!("page loaded: {} {}", webview.label(), payload.url().path()));
                perf::step(&format!("page loaded: {} {}", webview.label(), payload.url().path()));
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_history,
            history_loaded,
            remove_entry,
            toggle_pin,
            hide_panel,
            resize_menu,
            show_preview,
            resize_preview,
            hide_preview,
            paste_entry,
            library::library_data,
            library::open_library,
            library::take_screenshot,
            library::copy_entry,
            library::set_theme,
            library::open_releases,
            library::set_keep_screenshots,
            shots::remove_shot,
            shots::capture_area,
            shots::capture_text,
            shots::drag_shot,
            shots::toggle_lock_shot,
            shots::editor_done,
            perf::perf_mark,
            shots::pin_shot,
            shots::close_pin,
            shots::capture_screen,
            shots::capture_window,
            shots::cancel_capture,
            shots::thumb_copy,
            shots::close_thumb,
            shots::open_editor,
            shots::editor_copy,
            shots::editor_save
        ])
        .on_window_event(|window, event| {
            // The Library (and its editor page) only hides when closed;
            // Copycat stays in the menu bar.
            if window.label() == library::LIBRARY {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    library::window_closed(window.app_handle());
                }
            }
            // Clicking anywhere else closes the menu and its full-text panel.
            if window.label() == MENU {
                if let WindowEvent::Focused(false) = event {
                    let app = window.app_handle();
                    let opened = *app.state::<AppState>().opened_at.lock().unwrap();
                    if opened.elapsed() > SETTLE {
                        hide_windows(app);
                    }
                }
            }
        })
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let mtm = MainThreadMarker::new().expect("setup runs on the main thread");
            for label in [MENU, PREVIEW] {
                if let Some(w) = app.get_webview_window(label) {
                    // SAFETY: live NSWindow, not shown yet, main thread.
                    unsafe { panel::make_panel(w.ns_window()?, mtm) };
                }
            }
            if let Some(preview) = app.get_webview_window(PREVIEW) {
                preview.set_ignore_cursor_events(true)?;
            }
            shots::setup(app, mtm)?;

            let show = MenuItem::with_id(app, "show", "Open Copycat   ⇧⌘V", true, None::<&str>)?;
            let shoot = MenuItem::with_id(app, "screenshot", "Take Screenshot   ⇧⌘4", true, None::<&str>)?;
            let library = MenuItem::with_id(app, "library", "Library…", true, None::<&str>)?;
            let clear = MenuItem::with_id(app, "clear", "Clear History", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Copycat", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &shoot, &library, &clear, &quit])?;

            // A template image: macOS draws it black or white to match the menu bar.
            TrayIconBuilder::with_id("copycat")
                .icon(TrayImage::from_bytes(include_bytes!("../icons/tray.png"))?)
                .icon_as_template(true)
                .tooltip("Copycat")
                .menu(&menu)
                .show_menu_on_left_click(true)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => toggle_menu(app),
                    "screenshot" => shots::start(app),
                    "library" => library::open(app),
                    "clear" => {
                        app.state::<AppState>().history.lock().unwrap().clear();
                        publish(app);
                    }
                    "quit" => {
                        save_now(app);
                        app.exit(0)
                    }
                    _ => {}
                })
                .build(app)?;

            perf::since_launch("setup: windows and tray ready");
            if perf::bench() {
                // The real Copycat holds the shortcuts and watches the clipboard.
                library::load(app.handle());
                load_saved(app.handle());
                perf::since_launch("setup done");
                perf::run(app.handle());
                return Ok(());
            }
            let shortcut = Shortcut::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::KeyV);
            app.global_shortcut().on_shortcut(shortcut, |app, _, event| {
                if event.state == ShortcutState::Pressed {
                    toggle_menu(app);
                }
            })?;
            // ⇧⌘4, in place of macOS's own area screenshot. macOS handles that
            // key first unless it is switched off in System Settings (README).
            let screenshot = Shortcut::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::Digit4);
            if let Err(e) = app.global_shortcut().on_shortcut(screenshot, |app, _, event| {
                if event.state == ShortcutState::Pressed {
                    shots::start(app);
                }
            }) {
                // Another app (or macOS) holds ⇧⌘4; the menu item still works.
                eprintln!("copycat: could not register ⇧⌘4: {e}");
            }

            // ⇧⌘2: copy text from the screen (macOS leaves this key free).
            let text = Shortcut::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::Digit2);
            if let Err(e) = app.global_shortcut().on_shortcut(text, |app, _, event| {
                if event.state == ShortcutState::Pressed {
                    shots::start_text(app);
                }
            }) {
                eprintln!("copycat: could not register ⇧⌘2: {e}");
            }

            // One line at startup says whether macOS lets Copycat paste and
            // capture, so a missing permission shows up in the log at once.
            let line = format!(
                "started; accessibility {}, screen recording {}",
                if paste::accessibility_trusted(false) { "allowed" } else { "not allowed" },
                if capture::can_capture(false) { "allowed" } else { "not allowed" },
            );
            log_line(&line);
            library::load(app.handle());
            watch_clipboard(app.handle().clone());
            load_saved(app.handle());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Copycat failed to start")
        .run(|app, event| {
            // Opening Copycat again (Spotlight, Launchpad, Finder, the Dock)
            // while it runs in the menu bar opens the Library, like any app.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                library::open(app);
            }
        });
}
