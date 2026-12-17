//! Small copies of images for lists and previews. The Library and the
//! preview show pictures a few hundred points wide; decoding a full 5K
//! screenshot or a 40 MB TIFF for that is what made them slow. Each small
//! copy is made once, off the main thread, and kept in memory for the rest
//! of the run. A screenshot's is also saved next to it (`shots::preview`).

use std::collections::HashMap;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex};

use objc2::AnyThread;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
    CGInterpolationQuality,
};
use objc2_foundation::{NSData, NSDictionary, NSPoint, NSRect, NSSize};

/// Longest side, in pixels: 2× the largest place a small copy is shown.
pub const MAX_PX: f64 = 640.0;
/// Small copies are ~50 KB; past this many the cache starts over.
const CACHE_CAP: usize = 128;

static CACHE: Mutex<Option<HashMap<String, Arc<Vec<u8>>>>> = Mutex::new(None);

/// The small copy for `key` (e.g. "image/12"), made from `full` on first use.
pub fn get(key: &str, full: impl FnOnce() -> Option<Arc<Vec<u8>>>) -> Option<Arc<Vec<u8>>> {
    cached(key, || scaled_png(&full()?, MAX_PX))
}

/// The small copy for `key` from memory, or from `make` the first time.
pub fn cached(key: &str, make: impl FnOnce() -> Option<Vec<u8>>) -> Option<Arc<Vec<u8>>> {
    if let Some(hit) = CACHE.lock().unwrap().as_ref().and_then(|c| c.get(key).cloned()) {
        return Some(hit);
    }
    // Made without the lock held: two requests for the same key at once
    // both do the work, which is rare and harmless.
    let small = Arc::new(make()?);
    let mut cache = CACHE.lock().unwrap();
    let cache = cache.get_or_insert_with(HashMap::new);
    if cache.len() >= CACHE_CAP {
        cache.clear();
    }
    cache.insert(key.to_string(), small.clone());
    Some(small)
}

/// Stores a small copy made elsewhere (a new screenshot's, made from its
/// pixels before the full PNG exists).
pub fn put(key: &str, small: Vec<u8>) {
    CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(key.to_string(), Arc::new(small));
}

/// Forgets every small copy (the history's ids were renumbered).
pub fn clear() {
    *CACHE.lock().unwrap() = None;
}

/// PNG of `bytes` (any image macOS reads) scaled to fit `max_px`.
#[allow(unused_unsafe)]
pub fn scaled_png(bytes: &[u8], max_px: f64) -> Option<Vec<u8>> {
    let rep = unsafe { NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(bytes)) }?;
    let image = unsafe { rep.CGImage() }?;
    scaled_image(&image, max_px)
}

/// PNG of `image` scaled to fit `max_px`; never scaled up.
#[allow(unused_unsafe)]
pub fn scaled_image(image: &CGImage, max_px: f64) -> Option<Vec<u8>> {
    unsafe {
        let (w, h) = (CGImage::width(Some(image)) as f64, CGImage::height(Some(image)) as f64);
        let fit = (max_px / w.max(h).max(1.0)).min(1.0);
        let (tw, th) = ((w * fit).round().max(1.0) as usize, (h * fit).round().max(1.0) as usize);
        let space = CGColorSpace::new_device_rgb()?;
        let ctx = CGBitmapContextCreate(null_mut(), tw, th, 8, 0, Some(&space), CGImageAlphaInfo::PremultipliedLast.0)?;
        CGContext::set_interpolation_quality(Some(&ctx), CGInterpolationQuality::High);
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(tw as f64, th as f64));
        CGContext::draw_image(Some(&ctx), rect, Some(image));
        let small = CGBitmapContextCreateImage(Some(&ctx))?;
        let out = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &small);
        let data = out.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())?;
        Some(data.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::pixel_size;

    /// A 1200×600 PNG, drawn the same way.
    fn big_png() -> Vec<u8> {
        let tiny = crate::capture::tests::sample_png();
        // scaled_png never scales up, so draw the 4×2 sample bigger by hand.
        unsafe {
            let rep = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(&tiny)).unwrap();
            let image = rep.CGImage().unwrap();
            let space = CGColorSpace::new_device_rgb().unwrap();
            let ctx = CGBitmapContextCreate(null_mut(), 1200, 600, 8, 0, Some(&space), CGImageAlphaInfo::PremultipliedLast.0).unwrap();
            let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1200.0, 600.0));
            CGContext::draw_image(Some(&ctx), rect, Some(&image));
            let big = CGBitmapContextCreateImage(Some(&ctx)).unwrap();
            let out = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &big);
            out.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()).unwrap().to_vec()
        }
    }

    #[test]
    fn scales_to_fit_and_keeps_the_shape() {
        let small = scaled_png(&big_png(), MAX_PX).unwrap();
        assert_eq!(pixel_size(&small), Some((640, 320)));
    }

    #[test]
    fn never_scales_up() {
        let small = scaled_png(&crate::capture::tests::sample_png(), MAX_PX).unwrap();
        assert_eq!(pixel_size(&small), Some((4, 2)));
    }

    #[test]
    fn caches_by_key() {
        let mut made = 0;
        let a = get("test/1", || { made += 1; Some(Arc::new(big_png())) }).unwrap();
        let b = get("test/1", || { made += 1; Some(Arc::new(big_png())) }).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(made, 1);
    }
}
