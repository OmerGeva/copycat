//! Where the menu goes.
//!
//! Everything is in macOS points with the origin at the top-left of the main
//! screen: the space Tauri's `LogicalPosition` and the Accessibility API use.
//! Screen edges and the pointer come from AppKit, so they always agree.

use objc2::MainThreadMarker;
use objc2_app_kit::{NSEvent, NSScreen};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
}

/// Gap between the two panels.
const GAP: f64 = 4.0;
/// The arrow pointer hangs about 12 × 18 points down and right of its tip.
/// The menu starts just past it on the right, so it never covers it...
const RIGHT_OF_POINTER: f64 = 16.0;
/// ...or, when flipped, ends a little left of the tip (the arrow points away).
const LEFT_OF_POINTER: f64 = 8.0;
/// The tip sits level with the first row, not the top edge.
const ABOVE_TIP: f64 = 6.0;
/// Panels never come closer than this to a screen edge.
const MARGIN: f64 = 8.0;

/// The pointer position.
#[allow(unused_unsafe)]
pub fn pointer(mtm: MainThreadMarker) -> Option<(f64, f64)> {
    let main_height = NSScreen::screens(mtm).firstObject()?.frame().size.height;
    let m = unsafe { NSEvent::mouseLocation() };
    Some((m.x, main_height - m.y))
}

/// The usable area (no menu bar, no Dock) of the screen holding a point.
pub fn area_at(mtm: MainThreadMarker, x: f64, y: f64) -> Option<Rect> {
    let screens = NSScreen::screens(mtm);
    let main_height = screens.firstObject()?.frame().size.height;
    let flip = |r: objc2_foundation::NSRect| Rect {
        x: r.origin.x,
        y: main_height - (r.origin.y + r.size.height),
        w: r.size.width,
        h: r.size.height,
    };
    let holds = |r: &Rect| x >= r.x && x <= r.right() && y >= r.y && y <= r.bottom();
    screens
        .iter()
        .find(|s| holds(&flip(s.frame())))
        .or_else(|| screens.firstObject())
        .map(|s| flip(s.visibleFrame()))
}

fn fit(value: f64, size: f64, lo: f64, hi: f64) -> f64 {
    value.min(hi - MARGIN - size).max(lo + MARGIN)
}

/// Beside the pointer, never under it: to its right, or to its left when the
/// menu plus the full-text panel (`beside` wide) would not fit on the right.
/// Vertically it starts at the tip and slides up as far as needed to stay
/// on screen; being beside the pointer, it can.
pub fn place_menu(px: f64, py: f64, w: f64, h: f64, beside: f64, area: Rect) -> Rect {
    let mut x = px + RIGHT_OF_POINTER;
    if x + w + GAP + beside > area.right() - MARGIN {
        x = px - LEFT_OF_POINTER - w;
    }
    let y = py - ABOVE_TIP;
    Rect { x: fit(x, w, area.x, area.right()), y: fit(y, h, area.y, area.bottom()), w, h }
}

/// Beside the menu at the selected row, on the side away from the pointer
/// (`px`), so the two panels never sandwich it. The other side only when
/// that one is off screen.
pub fn place_preview(menu: Rect, px: f64, row_top: f64, w: f64, h: f64, area: Rect) -> Rect {
    let right = menu.right() + GAP;
    let left = menu.x - GAP - w;
    let menu_is_left_of_pointer = menu.right() <= px;
    let mut x = if menu_is_left_of_pointer { left } else { right };
    if x < area.x + MARGIN {
        x = right;
    } else if x + w > area.right() - MARGIN {
        x = left;
    }
    let y = menu.y + row_top - 6.0;
    Rect { x: fit(x, w, area.x, area.right()), y: fit(y, h, area.y, area.bottom()), w, h }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREVIEW_W: f64 = 320.0;
    const SCREEN: Rect = Rect { x: 0.0, y: 25.0, w: 1440.0, h: 850.0 };

    /// The area the arrow pointer covers when its tip is at (x, y).
    fn arrow(x: f64, y: f64) -> Rect {
        Rect { x, y, w: 12.0, h: 18.0 }
    }

    fn overlaps(a: Rect, b: Rect) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    #[test]
    fn opens_right_of_the_pointer_with_the_tip_at_the_first_row() {
        let r = place_menu(200.0, 300.0, 320.0, 400.0, PREVIEW_W, SCREEN);
        assert_eq!((r.x, r.y), (200.0 + RIGHT_OF_POINTER, 300.0 - ABOVE_TIP));
    }

    #[test]
    fn slides_up_near_the_bottom_without_covering_the_pointer() {
        let r = place_menu(200.0, 840.0, 320.0, 400.0, PREVIEW_W, SCREEN);
        assert_eq!(r.bottom(), SCREEN.bottom() - MARGIN);
        assert!(!overlaps(r, arrow(200.0, 840.0)));
    }

    #[test]
    fn flips_left_near_the_right_edge_without_covering_the_pointer() {
        let r = place_menu(1400.0, 300.0, 320.0, 400.0, PREVIEW_W, SCREEN);
        assert_eq!(r.right(), 1400.0 - LEFT_OF_POINTER);
        assert!(!overlaps(r, arrow(1400.0, 300.0)));
    }

    #[test]
    fn never_covers_the_pointer_anywhere_on_screen() {
        for px in (0..=1440).step_by(40) {
            for py in (25..=875).step_by(50) {
                let (px, py) = (px as f64, py as f64);
                let r = place_menu(px, py, 320.0, 400.0, PREVIEW_W, SCREEN);
                assert!(!overlaps(r, arrow(px, py)), "covers pointer at {px},{py}");
            }
        }
    }

    #[test]
    fn never_leaves_the_screen() {
        let r = place_menu(5.0, 30.0, 320.0, 2000.0, PREVIEW_W, SCREEN);
        assert!(r.x >= SCREEN.x && r.y >= SCREEN.y);
    }

    #[test]
    fn preview_stays_on_the_far_side_from_the_pointer() {
        let menu = place_menu(1400.0, 300.0, 320.0, 140.0, PREVIEW_W, SCREEN); // flipped left
        let p = place_preview(menu, 1400.0, 40.0, 320.0, 300.0, SCREEN);
        assert_eq!(p.right(), menu.x - GAP);
        assert!(!overlaps(p, arrow(1400.0, 300.0)));
    }

    #[test]
    fn preview_never_covers_the_pointer_anywhere_on_screen() {
        for px in (0..=1440).step_by(40) {
            for py in (25..=875).step_by(50) {
                let (px, py) = (px as f64, py as f64);
                let menu = place_menu(px, py, 320.0, 300.0, PREVIEW_W, SCREEN);
                let p = place_preview(menu, px, 60.0, 320.0, 260.0, SCREEN);
                assert!(!overlaps(p, arrow(px, py)), "covers pointer at {px},{py}");
                assert!(p.bottom() <= SCREEN.bottom() - MARGIN + 0.01);
            }
        }
    }
}
