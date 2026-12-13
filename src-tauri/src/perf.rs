//! Timing marks and a self-benchmark, for keeping Copycat fast.
//!
//! `Copycat --bench` (or `--bench-launch`, for the launch alone) starts a second instance that opens the menu, the
//! capture overlay and the Library, takes captures, writes how long each
//! step took to ~/Library/Logs/Copycat.log ("perf ..." lines), and quits.
//! It reads the saved history but never writes it, and its captures stay in
//! memory. Without the flag every mark here is one atomic load: nothing is
//! timed or logged.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};

static ON: AtomicBool = AtomicBool::new(false);
static LAUNCHED: OnceLock<Instant> = OnceLock::new();
/// When the step being timed began.
static T0: Mutex<Option<Instant>> = Mutex::new(None);

/// Call first thing in `main`: notes the launch time and reads `--bench`.
pub fn init() {
    let _ = LAUNCHED.set(Instant::now());
    if std::env::args().any(|a| a == "--bench" || a == "--bench-launch") {
        ON.store(true, Ordering::Relaxed);
    }
}

/// When the app started.
pub fn launched() -> Instant {
    *LAUNCHED.get_or_init(Instant::now)
}

/// True in the benchmark instance, which must not write any store.
pub fn bench() -> bool {
    ON.load(Ordering::Relaxed)
}

fn ms(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1000.0)
}

/// "perf <what>: N ms since launch".
pub fn since_launch(what: &str) {
    if bench() {
        let t = LAUNCHED.get().map(|t| t.elapsed()).unwrap_or_default();
        crate::log_line(&format!("perf {what}: {} since launch", ms(t)));
    }
}

/// Starts timing a step.
pub fn begin(what: &str) {
    if bench() {
        crate::log_line(&format!("perf --- {what}"));
        *T0.lock().unwrap() = Some(Instant::now());
    }
}

/// "perf   <what>: N ms" since the step began.
pub fn step(what: &str) {
    if bench() {
        let t = T0.lock().unwrap().map(|t| t.elapsed()).unwrap_or_default();
        crate::log_line(&format!("perf   {what}: {}", ms(t)));
    }
}

/// A free-standing measurement.
pub fn note(what: &str, took: Duration) {
    if bench() {
        crate::log_line(&format!("perf   {what}: {}", ms(took)));
    }
}

/// A page says it has painted (asked to by `painted` below).
#[tauri::command]
pub fn perf_mark(what: String, window: tauri::WebviewWindow) {
    step(&format!("{} {what}", window.label()));
}

/// Asks a window's page to report its next two frames: how long after the
/// page heard the request each one began. The line's own time (since the
/// step began) minus the second number is what reaching the page cost.
fn painted(app: &AppHandle, label: &str, what: &str) {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.eval(format!(
            "(()=>{{const t=performance.now();requestAnimationFrame(()=>{{const a=performance.now()-t;\
             requestAnimationFrame(()=>window.__TAURI__.core.invoke('perf_mark',{{what:\
             '{what}; page heard, then frame 1 at '+a.toFixed(1)+' ms, frame 2 at '+(performance.now()-t).toFixed(1)+' ms; '+document.visibilityState}}))}})}})()"
        ));
    }
}

fn on_main(app: &AppHandle, f: impl FnOnce(&AppHandle) + Send + 'static) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || f(&handle));
}

const PAUSE: Duration = Duration::from_millis(900);

/// The benchmark itself. Runs once the pages have loaded, then quits.
pub fn run(app: &AppHandle) {
    if !bench() {
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        // Every page loaded and the saved history read.
        for _ in 0..300 {
            if crate::history_is_loaded(&app) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        thread::sleep(Duration::from_millis(2500));
        if std::env::args().any(|a| a == "--bench-launch") {
            crate::log_line("perf done (launch only)");
            return app.exit(0);
        }
        since_launch("benchmark starts");

        for round in 1..=3 {
            begin(&format!("menu open, round {round}"));
            on_main(&app, |a| {
                crate::toggle_menu(a);
                step("toggle_menu returned");
            });
            painted(&app, crate::MENU, "painted");
            thread::sleep(PAUSE);
            on_main(&app, crate::hide_windows);
            thread::sleep(Duration::from_millis(300));
        }

        crate::bench_history(&app);

        for round in 1..=2 {
            begin(&format!("capture overlay open, round {round}"));
            crate::shots::start(&app);
            painted(&app, crate::shots::CAPTURE, "painted");
            thread::sleep(PAUSE);
            on_main(&app, |a| crate::shots::cancel_capture(a.clone()));
            thread::sleep(Duration::from_millis(300));
        }

        begin("capture an 800×600 area (from letting go)");
        crate::shots::start(&app);
        thread::sleep(PAUSE);
        begin("capture an 800×600 area (from letting go)");
        on_main(&app, |a| {
            crate::shots::capture_area(100.0, 100.0, 800.0, 600.0, a.clone());
            step("capture_area returned (overlay hides)");
        });
        thread::sleep(Duration::from_millis(1500));
        painted(&app, crate::shots::THUMB, "idle");

        crate::shots::start(&app);
        thread::sleep(PAUSE);
        begin("capture the whole screen (from clicking)");
        on_main(&app, |a| {
            crate::shots::capture_screen(a.clone());
            step("capture_screen returned (overlay hides)");
        });
        thread::sleep(Duration::from_millis(2500));

        crate::shots::bench_extras(&app);

        begin("Library open");
        on_main(&app, |a| {
            crate::library::open(a);
            step("library::open returned");
        });
        painted(&app, crate::library::LIBRARY, "painted");
        thread::sleep(Duration::from_millis(1500));

        begin("pin the newest screenshot");
        crate::shots::bench_pin(&app);

        begin("editor open (newest screenshot)");
        crate::shots::bench_open_editor(&app);
        thread::sleep(Duration::from_millis(2000));
        // The editor's export, and Done, checked in the real web view.
        if let Some(w) = app.get_webview_window(crate::library::LIBRARY) {
            let _ = w.eval(
                "(async()=>{const say=(what)=>window.__TAURI__.core.invoke('perf_mark',{what});try{\
                 const o=finished({x:0,y:0,w:image.naturalWidth,h:image.naturalHeight});\
                 const b=await new Promise(d=>o.toBlob(d,'image/png'));\
                 await say('editor export ok, '+b.size+' bytes');\
                 await window.__TAURI__.core.invoke('editor_done',new Uint8Array(await b.arrayBuffer()),{headers:{'shot-id':String(shotId)}});\
                 say('editor Done ok');}catch(e){say('editor export FAILED: '+e)}})()",
            );
        }
        thread::sleep(Duration::from_millis(2500));

        crate::log_line("perf done");
        app.exit(0);
    });
}
