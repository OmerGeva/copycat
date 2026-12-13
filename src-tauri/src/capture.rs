//! Screen capture: snapshots, the windows on screen, cropping, permission.
//!
//! Coordinates are macOS points with the origin at the top-left of the main
//! screen, the same space as `screen::Rect`. Displays are captured
//! in-process with ScreenCaptureKit (no subprocess, temp file or PNG round
//! trip); single windows still use the system `screencapture` tool, which
//! adds macOS's own window shadow.

use std::ffi::{c_void, CStr, CString};
use std::path::PathBuf;
use std::process::Command;

use std::ptr::NonNull;
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSArray, NSData, NSDictionary, NSError, NSPoint, NSRect, NSSize};
use objc2_screen_capture_kit::{
    SCCaptureResolutionType, SCContentFilter, SCRunningApplication, SCScreenshotManager, SCShareableContent,
    SCStreamConfiguration, SCWindow,
};

use crate::screen::Rect;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

type CFTypeRef = *const c_void;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayBounds(display: u32) -> CGRect;
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFTypeRef;
    fn CGRectMakeWithDictionaryRepresentation(dict: CFTypeRef, rect: *mut CGRect) -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFArrayGetCount(array: CFTypeRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CFTypeRef, index: isize) -> CFTypeRef;
    fn CFDictionaryGetValue(dict: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn CFNumberGetValue(number: CFTypeRef, kind: isize, out: *mut c_void) -> bool;
    fn CFStringCreateWithCString(alloc: CFTypeRef, s: *const i8, encoding: u32) -> CFTypeRef;
    fn CFStringGetCString(s: CFTypeRef, buf: *mut i8, len: isize, encoding: u32) -> bool;
    fn CFRelease(cf: CFTypeRef);
}

const ON_SCREEN_ONLY: u32 = 1;
const EXCLUDE_DESKTOP: u32 = 16;
const SINT64: isize = 4;
const FLOAT64: isize = 6;
const UTF8: u32 = 0x0800_0100;

/// Windows smaller than this (in points) are menus, tooltips and the like.
const MIN_WINDOW: f64 = 40.0;

/// macOS's Screen Recording permission. Without it, screenshots show only
/// the wallpaper. `ask` shows macOS's prompt (once) and adds Copycat to the
/// list in System Settings.
pub fn can_capture(ask: bool) -> bool {
    unsafe { CGPreflightScreenCaptureAccess() || (ask && CGRequestScreenCaptureAccess()) }
}

/// The display under a point: its CoreGraphics display id and its frame.
pub fn display_at(x: f64, y: f64) -> Option<(u32, Rect)> {
    let mut ids = [0u32; 16];
    let mut count = 0u32;
    unsafe { CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut count) };
    let frames: Vec<Rect> = ids[..count as usize]
        .iter()
        .map(|&d| {
            let b = unsafe { CGDisplayBounds(d) };
            Rect { x: b.origin.x, y: b.origin.y, w: b.size.width, h: b.size.height }
        })
        .collect();
    let index = frames
        .iter()
        .position(|r| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
        .unwrap_or(0);
    frames.get(index).map(|r| (ids[index], *r))
}

/// An app window on screen, for window capture.
#[derive(Clone, Debug, serde::Serialize)]
pub struct WindowInfo {
    pub id: u32,
    pub owner: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

struct Cf(CFTypeRef);
impl Drop for Cf {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) }
        }
    }
}

fn key(name: &str) -> Cf {
    let c = CString::new(name).unwrap();
    Cf(unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8) })
}

fn number<T: Default>(dict: CFTypeRef, name: &str, kind: isize) -> Option<T> {
    let v = unsafe { CFDictionaryGetValue(dict, key(name).0) };
    if v.is_null() {
        return None;
    }
    let mut out = T::default();
    unsafe { CFNumberGetValue(v, kind, &mut out as *mut T as *mut c_void) }.then_some(out)
}

fn string(dict: CFTypeRef, name: &str) -> Option<String> {
    let v = unsafe { CFDictionaryGetValue(dict, key(name).0) };
    if v.is_null() {
        return None;
    }
    let mut buf = [0i8; 256];
    unsafe { CFStringGetCString(v, buf.as_mut_ptr(), buf.len() as isize, UTF8) }
        .then(|| unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned())
}

/// Ordinary app windows on `display`, front to back, in display-relative
/// points. Copycat's own windows are left out.
pub fn windows_on(display: Rect) -> Vec<WindowInfo> {
    let me = std::process::id() as i64;
    let list = Cf(unsafe { CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP, 0) });
    if list.0.is_null() {
        return Vec::new();
    }
    let n = unsafe { CFArrayGetCount(list.0) };
    let mut out = Vec::new();
    for i in 0..n {
        let d = unsafe { CFArrayGetValueAtIndex(list.0, i) };
        let layer: i64 = number(d, "kCGWindowLayer", SINT64).unwrap_or(1);
        let pid: i64 = number(d, "kCGWindowOwnerPID", SINT64).unwrap_or(0);
        let alpha: f64 = number(d, "kCGWindowAlpha", FLOAT64).unwrap_or(1.0);
        if layer != 0 || pid == me || alpha <= 0.0 {
            continue;
        }
        let Some(id) = number::<i64>(d, "kCGWindowNumber", SINT64) else { continue };
        let bounds = unsafe { CFDictionaryGetValue(d, key("kCGWindowBounds").0) };
        let mut r = CGRect::default();
        if bounds.is_null() || !unsafe { CGRectMakeWithDictionaryRepresentation(bounds, &mut r) } {
            continue;
        }
        if r.size.width < MIN_WINDOW || r.size.height < MIN_WINDOW {
            continue;
        }
        let inside = r.origin.x < display.right()
            && r.origin.x + r.size.width > display.x
            && r.origin.y < display.bottom()
            && r.origin.y + r.size.height > display.y;
        if !inside {
            continue;
        }
        out.push(WindowInfo {
            id: id as u32,
            owner: string(d, "kCGWindowOwnerName").unwrap_or_default(),
            x: r.origin.x - display.x,
            y: r.origin.y - display.y,
            w: r.size.width,
            h: r.size.height,
        });
    }
    out
}

fn temp_png() -> PathBuf {
    // $TMPDIR is per user and readable by this user only. The counter keeps
    // two files made in the same nanosecond apart.
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("copycat-capture-{}-{}-{seq}.png", std::process::id(), nanos()))
}

fn nanos() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

/// Runs `screencapture` silently into a private temp file and returns the
/// PNG bytes; the file is deleted straight away.
fn screencapture(args: &[String]) -> Option<Vec<u8>> {
    let path = temp_png();
    let ok = Command::new("/usr/sbin/screencapture")
        .arg("-x") // no sound
        .arg("-t")
        .arg("png")
        .args(args)
        .arg(&path)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let bytes = std::fs::read(&path).ok();
    let _ = std::fs::remove_file(&path);
    if ok { bytes } else { None }
}


/// One window on its own, with its shadow, as macOS's window capture does.
pub fn snapshot_window(id: u32) -> Option<Vec<u8>> {
    screencapture(&[format!("-l{id}")])
}

/// A captured display picture, held as the system's own image (no encode).
pub struct Frame {
    pub image: CFRetained<CGImage>,
    /// Pixels per point.
    pub scale: f64,
}

// SAFETY: a CGImage is immutable and safe to use from any thread.
unsafe impl Send for Frame {}
unsafe impl Sync for Frame {}

/// How long to wait for ScreenCaptureKit before giving up.
const SCK_TIMEOUT: Duration = Duration::from_secs(5);

/// Display `display_id` as it is now, with Copycat's window `skip` (the
/// capture overlay) left out. Copycat's other visible windows, such as the
/// Library, stay in the picture. Blocks: call it off the main thread.
#[allow(unused_unsafe)]
pub fn grab_display(display_id: u32, skip: u32) -> Result<Frame, String> {
    unsafe {
        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move |content: *mut SCShareableContent, _err: *mut NSError| {
            let _ = tx.send(Retained::retain(content));
        });
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(false, true, &done);
        let content = rx
            .recv_timeout(SCK_TIMEOUT)
            .ok()
            .flatten()
            .ok_or("Screen Recording is not allowed for Copycat")?;
        let display = content
            .displays()
            .iter()
            .find(|d| d.displayID() == display_id)
            .ok_or("That display is gone")?;
        let me = std::process::id() as i32;
        let mine = |w: &SCWindow| w.owningApplication().is_some_and(|a| a.processID() == me);
        let windows = content.windows();
        let apps: Vec<Retained<SCRunningApplication>> =
            windows.iter().filter(|w| mine(w)).filter_map(|w| w.owningApplication()).take(1).collect();
        let keep: Vec<Retained<SCWindow>> = windows.iter().filter(|w| mine(w) && w.windowID() != skip).collect();
        let filter = SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(
            SCContentFilter::alloc(),
            &display,
            &NSArray::from_retained_slice(&apps),
            &NSArray::from_retained_slice(&keep),
        );
        let scale = (filter.pointPixelScale() as f64).max(1.0);
        let rect = filter.contentRect();
        let config = SCStreamConfiguration::new();
        config.setWidth((rect.size.width * scale).round() as usize);
        config.setHeight((rect.size.height * scale).round() as usize);
        config.setShowsCursor(false);
        config.setCaptureResolution(SCCaptureResolutionType::Best);

        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move |image: *mut CGImage, _err: *mut NSError| {
            let _ = tx.send(NonNull::new(image).map(|p| Frame { image: CFRetained::retain(p), scale }));
        });
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(&filter, &config, Some(&done));
        rx.recv_timeout(SCK_TIMEOUT).ok().flatten().ok_or_else(|| "The capture failed".to_string())
    }
}

/// `area` (points, relative to the display) of a frame, as an image.
pub fn crop_image(frame: &Frame, area: Rect) -> Option<CFRetained<CGImage>> {
    let s = frame.scale;
    let rect = NSRect::new(
        NSPoint::new((area.x * s).round(), (area.y * s).round()),
        NSSize::new((area.w * s).round().max(1.0), (area.h * s).round().max(1.0)),
    );
    CGImage::with_image_in_rect(Some(&frame.image), rect)
}

/// An image as PNG.
pub fn image_png(image: &CGImage) -> Option<Vec<u8>> {
    encode(image, NSBitmapImageFileType::PNG)
}

/// The whole frame as JPEG: a quick copy for the overlay's magnifier only.
pub fn frame_jpeg(frame: &Frame) -> Option<Vec<u8>> {
    encode(&frame.image, NSBitmapImageFileType::JPEG)
}

#[allow(unused_unsafe)]
fn encode(image: &CGImage, kind: NSBitmapImageFileType) -> Option<Vec<u8>> {
    unsafe {
        let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), image);
        let data = rep.representationUsingType_properties(kind, &NSDictionary::new())?;
        Some(data.to_vec())
    }
}

/// Pixel size of a PNG.
#[allow(unused_unsafe)]
pub fn pixel_size(png: &[u8]) -> Option<(u32, u32)> {
    let rep = unsafe { NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(png)) }?;
    Some((rep.pixelsWide().max(0) as u32, rep.pixelsHigh().max(0) as u32))
}

/// "2026-12-13 at 14.02.11", as macOS names screenshots.
fn stamp() -> String {
    Command::new("/bin/date")
        .arg("+%Y-%m-%d at %H.%M.%S")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| nanos().to_string())
}

/// A file to drag a screenshot out as: in a private temp folder that is
/// emptied at each drag (the app it was dropped on has its copy by then).
pub fn drag_file(png: &[u8]) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("copycat-drag");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("Screenshot {}.png", stamp()));
    std::fs::write(&path, png)?;
    Ok(path)
}

/// Where Save puts a screenshot: the Desktop, named like macOS does.
pub fn save_path() -> PathBuf {
    let stamp = stamp();
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let desktop = home.join("Desktop");
    let mut path = desktop.join(format!("Copycat {stamp}.png"));
    let mut n = 2;
    while path.exists() {
        path = desktop.join(format!("Copycat {stamp} ({n}).png"));
        n += 1;
    }
    path
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A 4×2 PNG: left half red, right half blue.
    pub(crate) fn sample_png() -> Vec<u8> {
        let path = temp_png();
        let ppm = b"P6\n4 2\n255\n\xff\0\0\xff\0\0\0\0\xff\0\0\xff\xff\0\0\xff\0\0\0\0\xff\0\0\xff";
        let src = path.with_extension("ppm");
        std::fs::write(&src, ppm).unwrap();
        Command::new("/usr/bin/sips").args(["-s", "format", "png"]).arg(&src).arg("--out").arg(&path).output().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(src);
        let _ = std::fs::remove_file(path);
        bytes
    }

    #[test]
    fn crop_takes_the_right_pixels_at_retina_scale() {
        let png = sample_png();
        assert_eq!(pixel_size(&png), Some((4, 2)));
        let rep = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(&png)).unwrap();
        let cg = rep.CGImage().unwrap();
        let frame = Frame { image: unsafe { CFRetained::retain(NonNull::from(&*cg)) }, scale: 2.0 };
        // 1×1 point at scale 2 = the 2×2 pixel right half.
        let right = image_png(&crop_image(&frame, Rect { x: 1.0, y: 0.0, w: 1.0, h: 1.0 }).unwrap()).unwrap();
        assert_eq!(pixel_size(&right), Some((2, 2)));
    }

    #[test]
    fn there_is_always_a_display() {
        let (n, frame) = display_at(10.0, 10.0).expect("a display");
        assert!(n >= 1 && frame.w > 0.0 && frame.h > 0.0);
    }
}
