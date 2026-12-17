//! Screenshots: ⇧⌘4 freezes the display under the pointer and shows the
//! capture overlay. A capture goes into its own list (the last 10, saved
//! encrypted like the clipboard history but apart from it), shows a
//! thumbnail in the corner, and opens in the markup editor from there.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use objc2::MainThreadMarker;
use objc2_core_graphics::CGImage;
use serde::Serialize;
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager};

use crate::history::{hash_bytes, Content, EntryView, History, Image};
use crate::screen::Rect;
use crate::store::{Store, Vault};
use crate::{capture, clipboard, hide_windows, now, panel, screen, AppState};

/// The full-screen capture overlay.
pub const CAPTURE: &str = "capture";
/// The thumbnail in the corner after a capture.
pub const THUMB: &str = "thumb";
/// A day, in seconds, for how long screenshots are kept (Preferences).
const DAY: u64 = 24 * 60 * 60;

/// The thumbnail takes the picture's shape inside this box.
const THUMB_MAX_W: f64 = 260.0;
const THUMB_MAX_H: f64 = 200.0;
/// Smallest a pinned screenshot can be made, in points.
const PIN_MIN: f64 = 60.0;
/// Longest side of the picture under the pointer while dragging, in pixels.
const DRAG_PREVIEW_PX: f64 = 240.0;
/// The copied-text card: a few lines of what was read.
const TEXT_CARD_H: f64 = 112.0;
/// So a thin strip still has room for its buttons.
const THUMB_MIN: f64 = 96.0;
const THUMB_MARGIN: f64 = 20.0;
/// Above everything, menu bar and Dock included.
const OVERLAY_LEVEL: isize = 1000;
/// Time for the overlay to leave the screen before a window is captured.
const WINDOW_SETTLE: Duration = Duration::from_millis(120);

/// The capture in progress while the overlay is open.
pub struct Snapshot {
    pub n: u64,
    /// CoreGraphics id of the display being captured.
    display_id: u32,
    /// The overlay's window number: left out of every picture.
    overlay: u32,
    /// A quick JPEG of the display for the magnifier. It arrives a moment
    /// after the overlay, which never waits for it.
    pub preview: Option<Arc<Vec<u8>>>,
}

pub struct Shots {
    pub current: Mutex<Option<Snapshot>>,
    /// The display of the last capture, for placing the thumbnail.
    last_display: Mutex<Option<Rect>>,
    /// Pixels per point of the last capture, for the editor's sizes.
    last_scale: Mutex<f64>,
    counter: AtomicU64,
    /// The screenshots themselves, newest first. Not the clipboard history.
    captures: Mutex<History>,
    /// Screenshots whose thumbnail is showing while their PNG is still
    /// being made (a fraction of a second after a capture).
    pending: Mutex<std::collections::HashSet<u64>>,
    store: Mutex<Option<Store>>,
    /// Reads the saved pictures and their small previews; `None` until the
    /// store is open, and for good when the Keychain gave no key.
    vault: Mutex<Option<Vault>>,
}

impl Default for Shots {
    fn default() -> Self {
        let captures = History::new(0, 0);
        Shots {
            current: Mutex::new(None),
            last_display: Mutex::new(None),
            last_scale: Mutex::new(2.0),
            counter: AtomicU64::new(0),
            captures: Mutex::new(captures),
            pending: Mutex::new(Default::default()),
            store: Mutex::new(None),
            vault: Mutex::new(None),
        }
    }
}

/// A screenshot's PNG, for `copycat://localhost/shot/<id>`.
/// A saved one is read from disk, without holding the list's lock.
pub fn image(app: &AppHandle, id: u64) -> Option<Arc<Vec<u8>>> {
    let image = app.state::<Shots>().captures.lock().unwrap().image(id);
    image?.bytes.get()
}

/// A screenshot's small copy for lists: from memory, else the one saved
/// next to it, else made from the picture once and saved for next time.
pub fn preview(app: &AppHandle, id: u64) -> Option<Arc<Vec<u8>>> {
    let vault = app.state::<Shots>().vault.lock().unwrap().clone();
    crate::thumbs::cached(&format!("shot/{id}"), || {
        if let Some(small) = vault.as_ref().and_then(|v| v.preview(id)) {
            return Some(small);
        }
        let small = crate::thumbs::scaled_png(&image_soon(app, id)?, crate::thumbs::MAX_PX)?;
        // Only next to a saved picture: an unsaved one has no file to sit by.
        if let Some(v) = vault.filter(|v| v.pixels(id).is_some()) {
            let _ = v.put_preview(id, &small);
        }
        Some(small)
    })
}

/// How long unpinned screenshots are kept, from Preferences.
fn kept_for(app: &AppHandle) -> Option<u64> {
    let days = app.state::<crate::library::Library>().prefs.lock().unwrap().keep_screenshots_days;
    days.map(|d| u64::from(d) * DAY)
}

/// Applies Preferences' "Keep screenshots": removes unpinned screenshots
/// older than that, and saves if any went. Returns how many went.
pub fn expire(app: &AppHandle) -> usize {
    let age = kept_for(app);
    let shots = app.state::<Shots>();
    let gone = {
        let mut captures = shots.captures.lock().unwrap();
        captures.set_screenshot_age(age);
        captures.expire_screenshots(now())
    };
    if gone > 0 {
        save(app);
    }
    gone
}

/// Bytes the saved screenshots take on disk; `None` when nothing is saved.
pub fn disk_size(app: &AppHandle) -> Option<u64> {
    let vault = app.state::<Shots>().vault.lock().unwrap().clone();
    vault.map(|v| v.disk_size())
}

/// Like `image`, but waits for a screenshot that was just taken and is
/// still being encoded. It can block for a moment: never on the main thread.
pub fn image_soon(app: &AppHandle, id: u64) -> Option<Arc<Vec<u8>>> {
    let shots = app.state::<Shots>();
    for _ in 0..200 {
        if let Some(bytes) = image(app, id) {
            return Some(bytes);
        }
        if !shots.pending.lock().unwrap().contains(&id) {
            return None;
        }
        thread::sleep(Duration::from_millis(10));
    }
    None
}

/// Loads the saved screenshots. Without a Keychain key nothing is saved.
pub fn load(app: &AppHandle) {
    let shots = app.state::<Shots>();
    let Some(store) = Store::open_in(&app.config().identifier, "screenshots") else { return };
    let mut store = store.keeping_images_on_disk();
    let t = std::time::Instant::now();
    let loaded = store.load();
    crate::perf::note(&format!("screenshots loaded from disk, {} entries", loaded.len()), t.elapsed());
    shots.captures.lock().unwrap().restore(loaded);
    crate::thumbs::clear(); // restoring renumbers anything captured meanwhile
    *shots.vault.lock().unwrap() = Some(store.vault());
    crate::library::refresh(app);
    if crate::perf::bench() {
        return; // the benchmark never writes the store
    }
    *shots.store.lock().unwrap() = Some(store);
    // Expired while Copycat was closed, and anything captured meanwhile.
    expire(app);
    save(app);
}

/// Saves the screenshot list on its own thread (captures are rare). Once a
/// picture is in its file, the copy in memory is let go: it is read from
/// disk when needed.
fn save(app: &AppHandle) {
    let worker = app.clone();
    thread::spawn(move || {
        let shots = worker.state::<Shots>();
        let entries = shots.captures.lock().unwrap().entries().to_vec();
        let vault = {
            let mut store = shots.store.lock().unwrap();
            let Some(store) = store.as_mut() else { return };
            if let Err(e) = store.save(&entries) {
                eprintln!("copycat: could not save screenshots: {e}");
                return;
            }
            store.vault()
        };
        shots.captures.lock().unwrap().move_to_disk(|id| vault.pixels(id));
        let ui = worker.clone();
        let _ = worker.run_on_main_thread(move || crate::library::refresh(&ui)); // the space used changed
    });
}

#[derive(Clone, Serialize)]
struct Start {
    n: u64,
    /// The mode the overlay opens in: "area", or "text" for ⇧⌘2.
    mode: &'static str,
    windows: Vec<capture::WindowInfo>,
    /// The pointer, in the display's points, so the loupe starts under it.
    px: f64,
    py: f64,
}

/// The magnifier's picture is ready.
#[derive(Clone, Serialize)]
struct Frozen {
    n: u64,
    scale: f64,
}

#[derive(Clone, Serialize)]
struct ThumbInfo {
    id: u64,
    width: u32,
    height: u32,
}

/// The thumbnail's size for a picture: its shape, fitted inside the box.
fn thumb_size(width: u32, height: u32) -> (f64, f64) {
    let (w, h) = (width.max(1) as f64, height.max(1) as f64);
    let fit = (THUMB_MAX_W / w).min(THUMB_MAX_H / h);
    ((w * fit).round().max(THUMB_MIN), (h * fit).round().max(THUMB_MIN))
}

fn hide(app: &AppHandle, label: &str) {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.hide();
    }
}

fn take(app: &AppHandle) -> Option<Snapshot> {
    app.state::<Shots>().current.lock().unwrap().take()
}

/// ⇧⌘4: shows the overlay at once, over the live screen; pressed again
/// while it is open, it cancels. The picture itself is taken when the
/// choice is made (capture_area / capture_screen), with the overlay left
/// out, so nothing waits on a snapshot up front.
pub fn start(app: &AppHandle) {
    open_overlay(app, "area");
}

/// ⇧⌘2: the overlay in Text mode: drag over text to copy it.
pub fn start_text(app: &AppHandle) {
    open_overlay(app, "text");
}

fn open_overlay(app: &AppHandle, mode: &'static str) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let Some(w) = handle.get_webview_window(CAPTURE) else { return };
        if w.is_visible().unwrap_or(false) {
            cancel_capture(handle.clone());
            return;
        }
        crate::perf::step("on the main thread");
        if !capture::can_capture(false) {
            // Without Screen Recording permission macOS shows Copycat only
            // the wallpaper. Never fail silently: ask, and open the page.
            thread::spawn(|| {
                if !capture::can_capture(true) {
                    eprintln!("copycat: no Screen Recording permission; opening System Settings");
                    let _ = std::process::Command::new("/usr/bin/open")
                        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
                        .status();
                }
            });
            return;
        }
        hide_windows(&handle); // the clipboard menu, if open
        hide(&handle, THUMB);
        let Some((px, py)) = screen::pointer(mtm) else { return };
        let Some((display_id, display)) = capture::display_at(px, py) else { return };
        crate::perf::step("pointer and display found");
        let Ok(ptr) = w.ns_window() else { return };
        // SAFETY: Tauri's live NSWindow, on the main thread.
        let overlay = unsafe { panel::window_number(ptr) };
        let shots = handle.state::<Shots>();
        let n = shots.counter.fetch_add(1, Ordering::SeqCst) + 1;
        *shots.current.lock().unwrap() = Some(Snapshot { n, display_id, overlay, preview: None });
        *shots.last_display.lock().unwrap() = Some(display);

        let windows = capture::windows_on(display);
        crate::perf::step("window list read");
        let _ = w.set_size(LogicalSize::new(display.w, display.h));
        let _ = w.set_position(LogicalPosition::new(display.x, display.y));
        let _ = w.emit("capture-start", Start { n, mode, windows, px: px - display.x, py: py - display.y });
        // SAFETY: as above.
        unsafe { panel::show_key(ptr) };
        crate::perf::step("overlay window shown");

        // The magnifier's picture, in the background.
        let worker = handle.clone();
        thread::spawn(move || {
            let t = std::time::Instant::now();
            let frame = match capture::grab_display(display_id, overlay) {
                Ok(f) => f,
                Err(e) => return eprintln!("copycat: {e}"),
            };
            crate::perf::note("magnifier: grab the display", t.elapsed());
            let t = std::time::Instant::now();
            let Some(jpeg) = capture::frame_jpeg(&frame) else { return };
            crate::perf::note(&format!("magnifier: JPEG encode, {} KB", jpeg.len() / 1024), t.elapsed());
            let shots = worker.state::<Shots>();
            *shots.last_scale.lock().unwrap() = frame.scale;
            let mut current = shots.current.lock().unwrap();
            let Some(s) = current.as_mut().filter(|s| s.n == n) else { return }; // cancelled meanwhile
            s.preview = Some(Arc::new(jpeg));
            drop(current);
            if let Some(w) = worker.get_webview_window(CAPTURE) {
                let _ = w.emit("capture-frozen", Frozen { n, scale: frame.scale });
            }
        });
    });
}

/// Adds a finished screenshot to the screenshot list and shows its
/// thumbnail. Called off the main thread: decoding and hashing a full
/// display's PNG takes a while, and the overlay must vanish at once.
/// Keeps a picture just taken from the screen. The thumbnail shows first,
/// from a small copy made straight from the pixels; encoding the full PNG
/// (0.1 to 0.2 s for a whole screen) follows, and nothing waits on it.
fn finish_picture(app: &AppHandle, picture: &CGImage) {
    let (width, height) = (CGImage::width(Some(picture)) as u32, CGImage::height(Some(picture)) as u32);
    let shots = app.state::<Shots>();
    let id = shots.captures.lock().unwrap().reserve_id();
    shots.pending.lock().unwrap().insert(id);
    if let Some(small) = crate::thumbs::scaled_image(picture, crate::thumbs::MAX_PX) {
        crate::thumbs::put(&format!("shot/{id}"), small);
    }
    crate::perf::step("small copy made");
    let ui = app.clone();
    let _ = app.run_on_main_thread(move || show_thumb(&ui, ThumbInfo { id, width, height }));

    let png = capture::image_png(picture);
    crate::perf::step(&format!("PNG encoded, {} KB", png.as_ref().map_or(0, |p| p.len() / 1024)));
    if let Some(png) = png {
        let image = Image { hash: hash_bytes(&png), bytes: png.into(), uti: "public.png".into(), width, height };
        let mut captures = shots.captures.lock().unwrap();
        captures.push_screenshot_as(id, image, now());
        captures.expire_screenshots(now());
    }
    let kept = shots.pending.lock().unwrap().remove(&id) && image(app, id).is_some();
    let ui = app.clone();
    let _ = app.run_on_main_thread(move || {
        if kept {
            crate::library::refresh(&ui);
        } else {
            hide(&ui, THUMB); // never a thumbnail of a picture that was not kept
        }
    });
    if kept {
        save(app);
    }
}

fn finish(app: &AppHandle, png: Vec<u8>) {
    crate::perf::step(&format!("PNG encoded, {} KB", png.len() / 1024));
    let Some((width, height)) = capture::pixel_size(&png) else { return };
    crate::perf::step("size read back (decodes the PNG)");
    let image = Image { hash: hash_bytes(&png), bytes: png.into(), uti: "public.png".into(), width, height };
    crate::perf::step("hashed");
    let shots = app.state::<Shots>();
    let id = {
        let mut captures = shots.captures.lock().unwrap();
        let id = captures.push_screenshot(image, now());
        captures.expire_screenshots(now());
        id
    };
    save(app);
    let ui = app.clone();
    let _ = app.run_on_main_thread(move || {
        crate::library::refresh(&ui);
        show_thumb(&ui, ThumbInfo { id, width, height });
    });
}

/// Runs the rest of a capture on its own thread.
fn finish_in_background(app: &AppHandle, work: impl FnOnce() -> Option<Vec<u8>> + Send + 'static) {
    let worker = app.clone();
    thread::spawn(move || {
        if let Some(png) = work() {
            finish(&worker, png);
        }
    });
}

fn show_thumb(app: &AppHandle, info: ThumbInfo) {
    let Some(t) = app.get_webview_window(THUMB) else { return };
    let display = app.state::<Shots>().last_display.lock().unwrap().unwrap_or(Rect { x: 0.0, y: 0.0, w: 1440.0, h: 900.0 });
    // Bottom-left of the usable area (above the Dock) of that display.
    let area = MainThreadMarker::new()
        .and_then(|mtm| screen::area_at(mtm, display.x + 1.0, display.y + 1.0))
        .unwrap_or(display);
    let (w, h) = thumb_size(info.width, info.height);
    let _ = t.set_size(LogicalSize::new(w, h));
    let _ = t.set_position(LogicalPosition::new(area.x + THUMB_MARGIN, area.bottom() - THUMB_MARGIN - h));
    let _ = t.emit("thumb-show", info);
    if let Ok(ptr) = t.ns_window() {
        // SAFETY: Tauri's live NSWindow, on the main thread.
        unsafe { panel::show_passive(ptr) };
    }
    crate::perf::step("thumbnail window shown");
}

// ---------- commands from the overlay (sync = main thread) ----------

#[tauri::command]
pub fn capture_area(x: f64, y: f64, w: f64, h: f64, app: AppHandle) {
    let snapshot = take(&app);
    hide(&app, CAPTURE);
    let Some(s) = snapshot else { return };
    thread::spawn(move || {
        if let Some(picture) = grab(&s).and_then(|f| capture::crop_image(&f, Rect { x, y, w, h })) {
            finish_picture(&app, &picture);
        }
    });
}

/// What the text card in the corner shows after ⇧⌘2.
#[derive(Clone, Serialize)]
struct TextInfo {
    /// Still reading: the card shows at once and fills in when this ends.
    reading: bool,
    /// The text that was copied; None when nothing readable was found.
    text: Option<String>,
}

/// Text mode: reads the text (or a QR code) in the area and puts it on the
/// clipboard, where Copycat's history keeps it like any other copy.
#[tauri::command]
pub fn capture_text(x: f64, y: f64, w: f64, h: f64, app: AppHandle) {
    let snapshot = take(&app);
    hide(&app, CAPTURE);
    let Some(s) = snapshot else { return };
    // Reading takes most of a second: say so at once, then fill it in.
    show_text_card(&app, TextInfo { reading: true, text: None });
    let worker = app.clone();
    thread::spawn(move || {
        let text = grab(&s)
            .and_then(|f| capture::crop_image(&f, Rect { x, y, w, h }))
            .and_then(|image| crate::ocr::read(&image));
        if let Some(t) = &text {
            // Not marked as Copycat's own write: it belongs in the history.
            clipboard::write(&Content::Text(t.clone()));
        }
        let ui = worker.clone();
        let _ = worker.run_on_main_thread(move || show_text_card(&ui, TextInfo { reading: false, text }));
    });
}

/// The corner card for copied text: the thumbnail window, in its text form.
fn show_text_card(app: &AppHandle, info: TextInfo) {
    let Some(t) = app.get_webview_window(THUMB) else { return };
    let display = app.state::<Shots>().last_display.lock().unwrap().unwrap_or(Rect { x: 0.0, y: 0.0, w: 1440.0, h: 900.0 });
    let area = MainThreadMarker::new()
        .and_then(|mtm| screen::area_at(mtm, display.x + 1.0, display.y + 1.0))
        .unwrap_or(display);
    let (w, h) = (THUMB_MAX_W, TEXT_CARD_H);
    let _ = t.set_size(LogicalSize::new(w, h));
    let _ = t.set_position(LogicalPosition::new(area.x + THUMB_MARGIN, area.bottom() - THUMB_MARGIN - h));
    let _ = t.emit("thumb-text", info);
    if let Ok(ptr) = t.ns_window() {
        // SAFETY: Tauri's live NSWindow, on the main thread.
        unsafe { panel::show_passive(ptr) };
    }
}

/// The display as it is now, without the overlay; logged when it fails.
fn grab(s: &Snapshot) -> Option<capture::Frame> {
    let frame = capture::grab_display(s.display_id, s.overlay).map_err(|e| eprintln!("copycat: {e}")).ok()?;
    crate::perf::step("display grabbed");
    Some(frame)
}

#[tauri::command]
pub fn capture_screen(app: AppHandle) {
    let snapshot = take(&app);
    hide(&app, CAPTURE);
    if let Some(s) = snapshot {
        thread::spawn(move || {
            if let Some(frame) = grab(&s) {
                finish_picture(&app, &frame.image);
            }
        });
    }
}

/// A window on its own, with its shadow. Taken live once the overlay is
/// gone, since the frozen picture has other windows over it.
#[tauri::command]
pub fn capture_window(id: u32, app: AppHandle) {
    take(&app);
    hide(&app, CAPTURE);
    finish_in_background(&app, move || {
        thread::sleep(WINDOW_SETTLE);
        capture::snapshot_window(id)
    });
}

#[tauri::command]
pub fn cancel_capture(app: AppHandle) {
    take(&app);
    if let Some(w) = app.get_webview_window(CAPTURE) {
        let _ = w.emit("capture-reset", ());
        let _ = w.hide();
    }
}

// ---------- commands from the thumbnail ----------

/// Puts a PNG on the clipboard. Copycat skips its own write, so a copied
/// screenshot does not land in the clipboard history.
fn copy_png(state: &AppState, bytes: Vec<u8>) {
    let Some((width, height)) = capture::pixel_size(&bytes) else { return };
    let content = Content::Image(Image { hash: hash_bytes(&bytes), bytes: bytes.into(), uti: "public.png".into(), width, height });
    let change = clipboard::write(&content);
    state.own_change.store(change, Ordering::SeqCst);
}

fn save_png(bytes: &[u8]) -> Result<String, String> {
    let path = capture::save_path();
    std::fs::write(&path, bytes).map_err(|e| format!("Could not save it: {e}"))?;
    Ok(path.display().to_string())
}

/// Off the main thread: reading a big PNG's size decodes it.
#[tauri::command]
pub fn thumb_copy(id: u64, app: AppHandle) {
    thread::spawn(move || {
        if let Some(bytes) = image_soon(&app, id) {
            copy_png(&app.state::<AppState>(), bytes.to_vec());
        }
    });
}

/// Drags a screenshot out of the window it was grabbed in (the thumbnail
/// or a Library card) as a PNG file, into any app that takes one. Dropped
/// from the thumbnail, the thumbnail closes, as after Copy.
#[tauri::command]
pub fn drag_shot(id: u64, app: AppHandle, window: tauri::WebviewWindow) -> Result<(), String> {
    let bytes = image(&app, id).ok_or("That screenshot is no longer kept.")?;
    let path = capture::drag_file(&bytes).map_err(|e| format!("Could not drag it: {e}"))?;
    // A small picture under the pointer while dragging.
    let preview = crate::thumbs::scaled_png(&bytes, DRAG_PREVIEW_PX).unwrap_or_default();
    let from_thumb = window.label() == THUMB;
    let ui = app.clone();
    drag::start_drag(
        &window,
        drag::DragItem::Files(vec![path]),
        drag::Image::Raw(preview),
        move |result, _| {
            if from_thumb && matches!(result, drag::DragResult::Dropped) {
                let a = ui.clone();
                let _ = ui.run_on_main_thread(move || hide(&a, THUMB));
            }
        },
        drag::Options::default(),
    )
    .map_err(|e| format!("Could not drag it: {e}"))
}

/// Pins a screenshot: its own small window, above every other window,
/// at the screenshot's real size (made smaller to fit on screen). Any
/// number can be pinned. Async, so the window is built off this thread.
#[tauri::command]
pub async fn pin_shot(id: u64, app: AppHandle) -> Result<(), String> {
    let bytes = image_soon(&app, id).ok_or("That screenshot is no longer kept.")?;
    let (pw, ph) = capture::pixel_size(&bytes).ok_or("Not a readable image.")?;
    let shots = app.state::<Shots>();
    let scale = *shots.last_scale.lock().unwrap();
    let display = shots.last_display.lock().unwrap().unwrap_or(Rect { x: 0.0, y: 0.0, w: 1440.0, h: 900.0 });
    let (w, h) = pin_size(pw as f64 / scale, ph as f64 / scale, display);
    let n = shots.counter.fetch_add(1, Ordering::SeqCst) + 1;
    tauri::WebviewWindowBuilder::new(&app, format!("pin-{n}"), tauri::WebviewUrl::App(format!("pin.html?id={id}").into()))
        .title("Pinned Screenshot")
        .inner_size(w, h)
        .position(display.x + (display.w - w) / 2.0, display.y + (display.h - h) / 2.0)
        .decorations(false)
        .transparent(true)
        .shadow(true)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .resizable(true)
        .min_inner_size(PIN_MIN, PIN_MIN)
        // Copycat is rarely the active app: the first click must move the pin.
        .accept_first_mouse(true)
        .build()
        .map_err(|e| format!("Could not pin it: {e}"))?;
    Ok(())
}

/// A pinned window's size: the picture's size in points, scaled down to at
/// most this share of the display.
fn pin_size(w: f64, h: f64, display: Rect) -> (f64, f64) {
    const SHARE: f64 = 0.6;
    let fit = (display.w * SHARE / w.max(1.0)).min(display.h * SHARE / h.max(1.0)).min(1.0);
    ((w * fit).round().max(PIN_MIN), (h * fit).round().max(PIN_MIN))
}

#[tauri::command]
pub fn close_pin(window: tauri::WebviewWindow) {
    if window.label().starts_with("pin-") {
        let _ = window.destroy();
    }
}

// ---------- the markup editor ----------

/// Opens a screenshot in the editor, a page of the Library window.
#[tauri::command]
pub fn open_editor(id: u64, app: AppHandle) {
    hide(&app, THUMB);
    // The editor is a page of the Library window; Back returns to the list.
    let Some(w) = app.get_webview_window(crate::library::LIBRARY) else { return };
    let scale = *app.state::<Shots>().last_scale.lock().unwrap();
    let _ = w.eval(format!("location.replace('editor.html?id={id}&scale={scale}')"));
    crate::library::show(&app);
}

/// The kept screenshots, newest first, for the Library.
pub fn views(app: &AppHandle) -> Vec<EntryView> {
    app.state::<Shots>().captures.lock().unwrap().views()
}

/// Locks a screenshot so "Keep screenshots" never deletes it, or unlocks
/// it. (In the list a locked screenshot is a pinned entry; "Pin" in the
/// Library is `pin_shot`, which floats it on screen.)
#[tauri::command]
pub fn toggle_lock_shot(id: u64, app: AppHandle) {
    app.state::<Shots>().captures.lock().unwrap().toggle_pin(id);
    save(&app);
    crate::library::refresh(&app);
}

#[tauri::command]
pub fn remove_shot(id: u64, app: AppHandle) {
    app.state::<Shots>().captures.lock().unwrap().remove(id);
    save(&app);
    crate::library::refresh(&app);
}

fn raw_png(request: &tauri::ipc::Request) -> Result<Vec<u8>, String> {
    match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => Ok(bytes.clone()),
        _ => Err("Expected the image's bytes.".into()),
    }
}

/// The edited image (PNG bytes from the editor) onto the clipboard.
#[tauri::command]
pub fn editor_copy(request: tauri::ipc::Request, app: AppHandle) -> Result<(), String> {
    let png = raw_png(&request)?;
    thread::spawn(move || copy_png(&app.state::<AppState>(), png));
    Ok(())
}

/// The edited image to the Desktop; returns the file's path.
/// Done in the editor: the edited picture replaces the screenshot it was
/// opened from (the `shot-id` header). Returns once it has, so the Library
/// the editor goes back to already shows it.
#[tauri::command]
pub async fn editor_done(request: tauri::ipc::Request<'_>, app: AppHandle) -> Result<(), String> {
    let id: u64 = request
        .headers()
        .get("shot-id")
        .and_then(|v| v.to_str().ok()?.parse().ok())
        .ok_or("Which screenshot is this?")?;
    let png = raw_png(&request)?;
    let (width, height) = capture::pixel_size(&png).ok_or("That is not a picture.")?;
    let image = Image { hash: hash_bytes(&png), bytes: png.into(), uti: "public.png".into(), width, height };
    app.state::<Shots>()
        .captures
        .lock()
        .unwrap()
        .replace_image(id, image)
        .ok_or("That screenshot is no longer in the Library.")?;
    save(&app);
    let ui = app.clone();
    let _ = app.run_on_main_thread(move || crate::library::refresh(&ui));
    Ok(())
}

#[tauri::command]
pub fn editor_save(request: tauri::ipc::Request) -> Result<String, String> {
    save_png(&raw_png(&request)?)
}

#[tauri::command]
pub fn close_thumb(app: AppHandle) {
    hide(&app, THUMB);
}

/// Makes the overlay and thumbnail non-activating panels; the overlay sits
/// above the menu bar and Dock.
pub fn setup(app: &tauri::App, mtm: MainThreadMarker) -> tauri::Result<()> {
    for label in [CAPTURE, THUMB] {
        if let Some(w) = app.get_webview_window(label) {
            let ptr = w.ns_window()?;
            // SAFETY: live NSWindow, not shown yet, main thread.
            unsafe { panel::make_panel(ptr, mtm) };
            if label == CAPTURE {
                unsafe { panel::set_level(ptr, OVERLAY_LEVEL) };
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pin_keeps_its_size_unless_it_is_too_big_for_the_screen() {
        let display = Rect { x: 0.0, y: 0.0, w: 1000.0, h: 800.0 };
        assert_eq!(pin_size(300.0, 200.0, display), (300.0, 200.0));
        assert_eq!(pin_size(2000.0, 1000.0, display), (600.0, 300.0));
        assert_eq!(pin_size(10.0, 10.0, display), (PIN_MIN, PIN_MIN));
    }

    #[test]
    fn thumbnail_takes_the_pictures_shape_inside_the_box() {
        assert_eq!(thumb_size(2600, 2000), (260.0, 200.0));
        assert_eq!(thumb_size(1000, 1000), (200.0, 200.0));
        assert_eq!(thumb_size(5200, 1000), (260.0, 96.0)); // a thin strip keeps room
        assert_eq!(thumb_size(0, 0), (200.0, 200.0));
    }
}

/// Benchmark: the costs around a kept full-screen screenshot.
pub(crate) fn bench_extras(app: &AppHandle) {
    use std::time::Instant;
    let newest = app.state::<Shots>().captures.lock().unwrap().views().first().map(|v| v.id);
    let Some(bytes) = newest.and_then(|id| image(app, id)) else { return };
    crate::perf::begin(&format!("around a kept screenshot ({} KB PNG)", bytes.len() / 1024));
    let t = Instant::now();
    let small = crate::thumbs::scaled_png(&bytes, crate::thumbs::MAX_PX);
    crate::perf::note(&format!("small copy for lists, {} KB", small.map(|s| s.len()).unwrap_or(0) / 1024), t.elapsed());
    let t = Instant::now();
    let _ = capture::pixel_size(&bytes);
    crate::perf::note("pixel_size (full decode?)", t.elapsed());
    let t = Instant::now();
    let _ = hash_bytes(&bytes);
    crate::perf::note("hash", t.elapsed());
    let t = Instant::now();
    let _ = bytes.to_vec();
    crate::perf::note("one copy of the bytes", t.elapsed());
    if let Some((display_id, _)) = capture::display_at(10.0, 10.0) {
        let t = Instant::now();
        if let Ok(frame) = capture::grab_display(display_id, 0) {
            crate::perf::note("grab the display again", t.elapsed());
            let t = Instant::now();
            let text = capture::crop_image(&frame, Rect { x: 100.0, y: 100.0, w: 800.0, h: 600.0 }).and_then(|i| crate::ocr::read(&i));
            crate::perf::note(&format!("read text in 800×600, {} chars", text.map(|t| t.len()).unwrap_or(0)), t.elapsed());
        }
    }
}

/// Benchmark: pins the newest screenshot, and the pin reports its picture.
pub(crate) fn bench_pin(app: &AppHandle) {
    let id = app.state::<Shots>().captures.lock().unwrap().views().first().map(|v| v.id);
    let Some(id) = id else { return };
    if let Err(e) = tauri::async_runtime::block_on(pin_shot(id, app.clone())) {
        return crate::log_line(&format!("perf   pin FAILED: {e}"));
    }
    thread::sleep(Duration::from_millis(1200));
    for (label, w) in app.webview_windows() {
        if label.starts_with("pin-") {
            let _ = w.eval(
                "window.__TAURI__.core.invoke('perf_mark',{what:'shows a picture '+document.getElementById('img').naturalWidth+' px wide'})",
            );
            thread::sleep(Duration::from_millis(400));
            let _ = w.destroy();
        }
    }
}

/// Benchmark: opens the newest screenshot in the editor.
pub(crate) fn bench_open_editor(app: &AppHandle) {
    let id = app.state::<Shots>().captures.lock().unwrap().views().first().map(|v| v.id);
    if let Some(id) = id {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || open_editor(id, handle));
    }
}
