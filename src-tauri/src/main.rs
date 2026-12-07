// Hide the console window on Windows release builds (harmless on macOS).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clipboard;
mod history;
mod icons;
mod panel;
mod paste;
mod screen;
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
const MENU: &str = "panel";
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
    let save_soon = state.save_soon.lock().unwrap().clone();
    if let Some(tx) = save_soon {
        let _ = tx.send(());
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

/// Loads the saved history, then saves half a second after the last change,
/// on its own thread so the menu never waits on the disk.
fn start_store(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Some(mut store) = store::Store::open(&app.config().identifier) else {
        eprintln!("copycat: no Keychain key, so the history will not be saved");
        return;
    };
    let loaded = store.load();
    state.history.lock().unwrap().restore(loaded);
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
    let _ = app.emit_to(MENU, "history", state.views());
}

// ---------- commands called by the panels (sync = main thread) ----------

#[tauri::command]
fn get_history(state: State<AppState>) -> Vec<EntryView> {
    state.views()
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

fn hide_windows(app: &AppHandle) {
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

fn toggle_menu(app: &AppHandle) {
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

/// Polls the pasteboard's change counter; macOS has no change notification.
/// Reading the counter is a single cheap call; contents are read only when
/// it moves.
fn watch_clipboard(app: AppHandle) {
    thread::spawn(move || {
        let mut last = clipboard::change_count();
        loop {
            thread::sleep(POLL_EVERY);
            let count = clipboard::change_count();
            if count == last {
                continue;
            }
            last = count;
            let state = app.state::<AppState>();
            if count == state.own_change.load(Ordering::SeqCst) {
                continue; // Copycat's own paste
            }

            let clipboard::Read::Content(content) = clipboard::read() else { continue };
            let source = clipboard::frontmost_app();
            if clipboard::is_ignored_app(source.as_ref()) {
                continue;
            }
            if state.history.lock().unwrap().push(content, source, now()) {
                publish(&app);
            }
        }
    });
}

/// Serves the panels, straight from memory with no base64 step:
/// `copycat://localhost/image/<entry id>` for copied images and
/// `copycat://localhost/icon/<bundle id>` for app icons.
fn asset_response(app: &AppHandle, path: &str) -> Response<Vec<u8>> {
    // Copied images are never cached: entry ids restart at every launch, and
    // nothing you copied should end up in a cache on disk. App icons are
    // public and never change, so they may be.
    let found = if let Some(id) = path.strip_prefix("/image/") {
        id.parse::<u64>()
            .ok()
            .and_then(|id| app.state::<AppState>().history.lock().unwrap().image(id))
            .map(|i| (if i.uti == "public.png" { "image/png" } else { "image/tiff" }, i.bytes, "no-store"))
    } else if let Some(id) = path.strip_prefix("/icon/") {
        icons::png(id).map(|b| ("image/png", b, "max-age=31536000, immutable"))
    } else {
        None
    };
    match found {
        Some((kind, bytes, cache)) => Response::builder()
            .header("Content-Type", kind)
            .header("Cache-Control", cache)
            .body(bytes.to_vec())
            .unwrap(),
        None => Response::builder().status(404).body(Vec::new()).unwrap(),
    }
}

fn main() {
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
        })
        .register_uri_scheme_protocol("copycat", |ctx, request| {
            asset_response(ctx.app_handle(), request.uri().path())
        })
        .invoke_handler(tauri::generate_handler![
            get_history,
            remove_entry,
            toggle_pin,
            hide_panel,
            resize_menu,
            show_preview,
            resize_preview,
            hide_preview,
            paste_entry
        ])
        .on_window_event(|window, event| {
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

            let show = MenuItem::with_id(app, "show", "Open Copycat   ⇧⌘V", true, None::<&str>)?;
            let clear = MenuItem::with_id(app, "clear", "Clear History", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Copycat", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &clear, &quit])?;

            // A template image: macOS draws it black or white to match the menu bar.
            TrayIconBuilder::with_id("copycat")
                .icon(TrayImage::from_bytes(include_bytes!("../icons/tray.png"))?)
                .icon_as_template(true)
                .tooltip("Copycat")
                .menu(&menu)
                .show_menu_on_left_click(true)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => toggle_menu(app),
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

            let shortcut = Shortcut::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::KeyV);
            app.global_shortcut().on_shortcut(shortcut, |app, _, event| {
                if event.state == ShortcutState::Pressed {
                    toggle_menu(app);
                }
            })?;

            start_store(app.handle());
            watch_clipboard(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Copycat failed to start");
}
