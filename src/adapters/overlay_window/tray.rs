//! Menu-bar tray icon: the default (no-CLI-flags) launch's only visible
//! entry point into the settings and Anki-export windows, which otherwise
//! only exist behind CLI flags — without this, double-clicking the packaged
//! app shows nothing at all.
//!
//! This lives inside the overlay's own winit event loop rather than getting
//! one of its own: `eframe` windows need their own event loop, and winit
//! allows exactly one per thread. So "opening" a window from here means
//! spawning the same binary as a child process with the matching flag, not
//! creating an in-process window.

use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use winit::event_loop::EventLoopProxy;

use crate::adapters::overlay_window::app::AppEvent;

const TRAY_ICON_PNG: &[u8] = include_bytes!("../../../assets/tray-icon.png");

const ID_TOGGLE_WATCH: &str = "kotoba.toggle-watch";
const ID_SETTINGS: &str = "kotoba.settings";
const ID_ANKI_EXPORT: &str = "kotoba.anki-export";
const ID_QUIT: &str = "kotoba.quit";

#[derive(Debug, Clone, Copy)]
pub enum TrayAction {
    ToggleWatch,
    OpenSettings,
    OpenAnkiExport,
    Quit,
}

impl TrayAction {
    fn from_menu_id(id: &MenuId) -> Option<Self> {
        match id.0.as_str() {
            ID_TOGGLE_WATCH => Some(Self::ToggleWatch),
            ID_SETTINGS => Some(Self::OpenSettings),
            ID_ANKI_EXPORT => Some(Self::OpenAnkiExport),
            ID_QUIT => Some(Self::Quit),
            _ => None,
        }
    }
}

pub fn open_settings_window() {
    spawn_self(&["--settings-ui"]);
}

pub fn open_anki_export_window() {
    spawn_self(&["--anki-export"]);
}

pub fn watch_label(watching: bool) -> &'static str {
    if watching {
        "Pause Translation"
    } else {
        "Resume Translation"
    }
}

/// The settings/export windows this process spawned, so "Quit kotoba" can
/// take them down too — they are separate processes and would outlive a
/// plain exit.
static CHILD_WINDOWS: std::sync::Mutex<Vec<std::process::Child>> = std::sync::Mutex::new(Vec::new());

fn spawn_self(args: &[&str]) {
    let Ok(exe) = std::env::current_exe() else {
        tracing::warn!(target: "kotoba::overlay", "current_exe unavailable; cannot open window");
        return;
    };
    match std::process::Command::new(exe).args(args).spawn() {
        Ok(child) => {
            if let Ok(mut children) = CHILD_WINDOWS.lock() {
                children.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
                children.push(child);
            }
        }
        Err(e) => {
            tracing::warn!(target: "kotoba::overlay", error = %e, "failed to launch window");
        }
    }
}

pub fn quit() -> ! {
    if let Ok(mut children) = CHILD_WINDOWS.lock() {
        for child in children.iter_mut() {
            let _ = child.kill();
        }
    }
    std::process::exit(0)
}

/// On notched MacBooks a crowded menu bar pushes the newest status item
/// under the camera housing, where it exists but cannot be seen. AppKit
/// persists the item's slot under this defaults key (the same one ⌘-dragging
/// writes), so seed a first-run position safely right of any notch — 400pt
/// from the right edge clears the housing on every notched screen. A user's
/// own ⌘-drag afterwards overwrites it and is respected.
#[cfg(target_os = "macos")]
fn seed_menu_bar_position() {
    use objc2_foundation::{NSString, NSUserDefaults};
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = NSString::from_str("NSStatusItem Preferred Position Item-0");
    if defaults.objectForKey(&key).is_none() {
        defaults.setDouble_forKey(400.0, &key);
    }
}

fn load_icon() -> Option<Icon> {
    let decoded = image::load_from_memory(TRAY_ICON_PNG).ok()?.to_rgba8();
    let (w, h) = decoded.dimensions();
    Icon::from_rgba(decoded.into_raw(), w, h).ok()
}

/// The live tray handle: dropping `icon` removes it from the menu bar, and
/// `watch_item` is kept so the pause/resume label can track the watch state.
pub struct Tray {
    pub _icon: TrayIcon,
    pub watch_item: MenuItem,
}

/// Builds the tray icon and its menu. Must be called from
/// `ApplicationHandler::new_events` on `StartCause::Init`, not `resumed` —
/// matching tray-icon's own documented winit integration, since macOS needs
/// the run loop to have actually started first.
pub fn build(watching: bool) -> Option<Tray> {
    #[cfg(target_os = "macos")]
    seed_menu_bar_position();
    let icon = load_icon()?;
    let menu = Menu::new();
    let header = MenuItem::new("★ kotoba", false, None);
    let toggle_watch = MenuItem::with_id(ID_TOGGLE_WATCH, watch_label(watching), true, None);
    let settings = MenuItem::with_id(ID_SETTINGS, "Settings…", true, None);
    let anki = MenuItem::with_id(ID_ANKI_EXPORT, "Export to Anki…", true, None);
    let quit = MenuItem::with_id(ID_QUIT, "Quit kotoba", true, None);
    menu.append(&header).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&toggle_watch).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&settings).ok()?;
    menu.append(&anki).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&quit).ok()?;

    let icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("kotoba \u{2014} always-on AI screen-translation overlay")
        .with_icon(icon)
        .build()
        .ok()?;

    Some(Tray {
        _icon: icon,
        watch_item: toggle_watch,
    })
}

/// Forwards menu clicks into the winit event loop as `AppEvent::Tray`. Must
/// be registered before the event loop starts running.
pub fn install_event_forwarding(proxy: EventLoopProxy<AppEvent>) {
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if let Some(action) = TrayAction::from_menu_id(&event.id) {
            let _ = proxy.send_event(AppEvent::Tray(action));
        }
    }));
}
