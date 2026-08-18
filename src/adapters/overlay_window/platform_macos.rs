use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSView, NSWindow, NSWindowCollectionBehavior,
    NSWindowSharingType,
};
use objc2_foundation::MainThreadMarker;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// `NSScreenSaverWindowLevel`. `NSStatusWindowLevel` (25) is below another
/// app's native-fullscreen window, so the band vanishes the moment a game
/// goes fullscreen even though `CanJoinAllSpaces` puts it on the right Space.
const NS_OVERLAY_WINDOW_LEVEL: isize = 1000;

pub fn set_accessory_activation_policy() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.activate();
}

/// The packaged bundle is `LSUIElement` so the overlay stays out of the
/// Dock, but the settings/export windows should behave like normal apps —
/// Dock icon, ⌘Tab. Called on their first frame, once AppKit has finished
/// launching and the Info.plist policy has been applied.
pub fn set_regular_activation_policy() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    app.activate();
}

pub fn configure_for_overlay(window: &Window) {
    if let Some(ns_window) = ns_window(window) {
        let behavior = NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle;
        ns_window.setCollectionBehavior(behavior);
        ns_window.setLevel(NS_OVERLAY_WINDOW_LEVEL);
        ns_window.setHasShadow(false);
        ns_window.setIgnoresMouseEvents(true);
        // Excluded from screen capture (CGWindowListCreateImage skips
        // sharing-none windows): the watcher must never OCR its own band, or
        // it re-translates its own subtitle and the blank read that would
        // hide it never comes.
        ns_window.setSharingType(NSWindowSharingType::None);
    }
}

pub fn raise_to_front(window: &Window) {
    if let Some(ns_window) = ns_window(window) {
        ns_window.setLevel(NS_OVERLAY_WINDOW_LEVEL);
        ns_window.orderFrontRegardless();
    }
}

fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
    let handle = window.window_handle().ok()?;
    let raw = handle.as_raw();
    let RawWindowHandle::AppKit(appkit) = raw else {
        return None;
    };
    let view_ptr = appkit.ns_view.as_ptr().cast::<NSView>();
    unsafe {
        let view: &NSView = view_ptr.as_ref()?;
        view.window()
    }
}
