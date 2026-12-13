//! Turns Tauri's windows into non-activating panels, the kind Spotlight and
//! Raycast use: the menu takes the keyboard while the app you were typing in
//! stays active, keeps its text field focused, and gets ⌘V the moment the
//! menu closes.

use std::ffi::c_void;

use objc2::runtime::AnyClass;
use objc2::{define_class, ClassType, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSPanel, NSResponder, NSWindow, NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::NSObject;

define_class!(
    // A plain NSPanel that may take the keyboard but never becomes the main
    // window. No instance variables, so it can replace a window's class.
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CopycatPanel"]
    struct CopycatPanel;

    impl CopycatPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }
    }
);

#[link(name = "objc")]
extern "C" {
    fn object_setClass(obj: *mut c_void, cls: *const AnyClass) -> *const AnyClass;
}

/// Above other apps' windows, like a menu.
const POPUP_MENU_LEVEL: isize = 101;

/// # Safety
/// `ns_window` must be a live NSWindow that has not been shown yet.
pub unsafe fn make_panel(ns_window: *mut c_void, _mtm: MainThreadMarker) {
    object_setClass(ns_window, CopycatPanel::class());
    let window = &*(ns_window as *const NSWindow);
    window.setStyleMask(window.styleMask() | NSWindowStyleMask::NonactivatingPanel);
    window.setLevel(POPUP_MENU_LEVEL);
    window.setHidesOnDeactivate(false);
    // Appear and disappear instantly; macOS would otherwise fade or zoom.
    window.setAnimationBehavior(NSWindowAnimationBehavior::None);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Transient,
    );
}

/// Raises a panel to a window level (e.g. above the menu bar).
///
/// # Safety
/// `ns_window` must be a live NSWindow; main thread only.
pub unsafe fn set_level(ns_window: *mut c_void, level: isize) {
    (*(ns_window as *const NSWindow)).setLevel(level);
}

/// Shows and takes the keyboard without activating Copycat.
///
/// # Safety
/// `ns_window` must be a live NSWindow; main thread only.
pub unsafe fn show_key(ns_window: *mut c_void) {
    (*(ns_window as *const NSWindow)).makeKeyAndOrderFront(None);
}

/// Shows without taking the keyboard.
///
/// # Safety
/// `ns_window` must be a live NSWindow; main thread only.
pub unsafe fn show_passive(ns_window: *mut c_void) {
    (*(ns_window as *const NSWindow)).orderFrontRegardless();
}

/// The window's number, as the window server and ScreenCaptureKit know it.
///
/// # Safety
/// `ns_window` must be a live NSWindow; main thread only.
pub unsafe fn window_number(ns_window: *mut c_void) -> u32 {
    (*(ns_window as *const NSWindow)).windowNumber() as u32
}
