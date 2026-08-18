//! Shared Y2K desktop-pixel UI kit for kotoba's eframe windows (settings,
//! Anki export): palette, fonts, and hand-painted window chrome.

pub mod chrome;
pub mod theme;

/// Promotes this process from the bundle's `LSUIElement` accessory default
/// to a regular app (Dock icon, ⌘Tab). Must run after AppKit has finished
/// launching, so callers invoke it from their first `ui` frame.
pub fn adopt_regular_app_presence() {
    #[cfg(target_os = "macos")]
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(crate::adapters::overlay_window::macos_set_regular_activation_policy);
    }
}
