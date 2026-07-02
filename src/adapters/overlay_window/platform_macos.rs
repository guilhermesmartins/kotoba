use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSView, NSWindow, NSWindowCollectionBehavior,
};
use objc2_foundation::MainThreadMarker;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

const NS_STATUS_WINDOW_LEVEL: isize = 25;

pub fn set_accessory_activation_policy() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.activate();
}

pub fn configure_for_overlay(window: &Window) {
    if let Some(ns_window) = ns_window(window) {
        let behavior = NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle;
        ns_window.setCollectionBehavior(behavior);
        ns_window.setLevel(NS_STATUS_WINDOW_LEVEL);
        ns_window.setHasShadow(false);
        ns_window.setIgnoresMouseEvents(true);
    }
}

pub fn raise_to_front(window: &Window) {
    if let Some(ns_window) = ns_window(window) {
        ns_window.setLevel(NS_STATUS_WINDOW_LEVEL);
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
