//! Real app icons, straight from macOS: whatever icon Finder shows for the
//! app is what Copycat shows. Rendered once per app at 64 px (32 pt on a
//! Retina screen) and kept in memory.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use objc2::AnyThread;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

const PIXELS: f64 = 64.0;

/// `None` cached too, so an app with no icon is only looked up once.
static CACHE: Mutex<Option<HashMap<String, Option<Arc<Vec<u8>>>>>> = Mutex::new(None);

/// A bundle identifier is letters, digits, dots, dashes and underscores.
/// Anything else is refused before it reaches AppKit.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 255 && id.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
}

/// PNG bytes of the app's icon.
pub fn png(bundle_id: &str) -> Option<Arc<Vec<u8>>> {
    if !valid_id(bundle_id) {
        return None;
    }
    let mut cache = CACHE.lock().unwrap();
    cache
        .get_or_insert_with(HashMap::new)
        .entry(bundle_id.to_string())
        .or_insert_with(|| render(bundle_id).map(Arc::new))
        .clone()
}

#[allow(unused_unsafe)]
fn render(bundle_id: &str) -> Option<Vec<u8>> {
    unsafe {
        let ws = NSWorkspace::sharedWorkspace();
        let url = ws.URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle_id))?;
        let path = url.path()?;
        let icon = ws.iconForFile(&path);
        let mut rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(PIXELS, PIXELS));
        let cg = icon.CGImageForProposedRect_context_hints(&mut rect, None, None)?;
        let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg);
        let data = rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())?;
        Some(data.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_bundle_ids_and_refuses_anything_else() {
        assert!(valid_id("com.google.Chrome"));
        assert!(valid_id("com.anthropic.claudefordesktop"));
        assert!(!valid_id(""));
        assert!(!valid_id("../etc/passwd"));
        assert!(!valid_id("com.app/x"));
    }

    #[test]
    fn renders_a_png_for_an_app_every_mac_has() {
        let finder = png("com.apple.finder").expect("Finder icon");
        assert_eq!(&finder[1..4], b"PNG");
        assert!(png("com.example.not-installed").is_none());
    }
}
