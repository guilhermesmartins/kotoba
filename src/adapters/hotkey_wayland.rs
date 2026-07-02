//! XDG GlobalShortcuts portal adapter for Wayland.
//!
//! WHY: Wayland compositors do not expose a global key grab to clients the way
//! X11 does. The portable mechanism is `org.freedesktop.portal.GlobalShortcuts`,
//! implemented by GNOME 45+ and KDE Plasma 6 (and partially by other portals).
//! On wlroots-based compositors (sway, Hyprland, river) the portal is typically
//! NOT implemented yet, in which case `WaylandHotkeyListener::new` will return
//! `HotkeyError::Backend(...)` and the composition root should fall back.

use std::sync::Arc;

use async_trait::async_trait;
use futures::StreamExt;
use tokio::sync::{Mutex, mpsc};

use crate::domain::hotkey::{Code, HotkeyCombo, Modifiers};
use crate::ports::hotkey_listener::{HotkeyError, HotkeyEvent, HotkeyListener};

const TRANSLATE_ID: &str = "translate";
const TOGGLE_WATCH_ID: &str = "toggle-watch";
const DISMISS_ID: &str = "dismiss";
const CYCLE_SPEED_ID: &str = "cycle-speed";

pub struct WaylandHotkeyListener {
    rx: Mutex<mpsc::UnboundedReceiver<HotkeyEvent>>,
    // The keep-alive task holds the portal session open; dropping the handle
    // tears the portal session down.
    _task: Arc<tokio::task::JoinHandle<()>>,
}

impl WaylandHotkeyListener {
    pub async fn new(
        translate: &HotkeyCombo,
        toggle_watch: &HotkeyCombo,
        dismiss: &HotkeyCombo,
        cycle_speed: &HotkeyCombo,
    ) -> Result<Self, HotkeyError> {
        use ashpd::desktop::global_shortcuts::{
            BindShortcutsOptions, GlobalShortcuts, NewShortcut,
        };
        use ashpd::desktop::session::CreateSessionOptions;

        let proxy = GlobalShortcuts::new()
            .await
            .map_err(|e| HotkeyError::Backend(format!("portal proxy: {e}")))?;

        let session = proxy
            .create_session(CreateSessionOptions::default())
            .await
            .map_err(|e| HotkeyError::Backend(format!("create_session: {e}")))?;

        let shortcuts: [NewShortcut; 4] = [
            NewShortcut::new(TRANSLATE_ID, "Translate the current screen now")
                .preferred_trigger(combo_to_xdg(translate).as_str()),
            NewShortcut::new(TOGGLE_WATCH_ID, "Toggle automatic watching")
                .preferred_trigger(combo_to_xdg(toggle_watch).as_str()),
            NewShortcut::new(DISMISS_ID, "Dismiss the subtitle")
                .preferred_trigger(combo_to_xdg(dismiss).as_str()),
            NewShortcut::new(CYCLE_SPEED_ID, "Cycle the typewriter reveal speed")
                .preferred_trigger(combo_to_xdg(cycle_speed).as_str()),
        ];

        let bind_request = proxy
            .bind_shortcuts(&session, &shortcuts, None, BindShortcutsOptions::default())
            .await
            .map_err(|e| HotkeyError::Backend(format!("bind_shortcuts: {e}")))?;
        bind_request
            .response()
            .map_err(|e| HotkeyError::AlreadyInUse(format!("bind_shortcuts response: {e}")))?;

        let (tx, rx) = mpsc::unbounded_channel();

        let activated = proxy
            .receive_activated()
            .await
            .map_err(|e| HotkeyError::Backend(format!("receive_activated: {e}")))?;

        tracing::info!(
            target: "kotoba::hotkey",
            translate = %translate,
            toggle_watch = %toggle_watch,
            dismiss = %dismiss,
            cycle_speed = %cycle_speed,
            "wayland portal hotkeys bound (user may need to confirm bindings in the system UI)"
        );

        // Move the portal proxy + session into the spawned task so they stay
        // alive for the lifetime of the listener.
        let task = tokio::spawn(async move {
            let _keepalive = (proxy, session);
            let mut activated = activated;
            while let Some(event) = activated.next().await {
                let kind = match event.shortcut_id() {
                    TRANSLATE_ID => Some(HotkeyEvent::TranslateNow),
                    TOGGLE_WATCH_ID => Some(HotkeyEvent::ToggleWatch),
                    DISMISS_ID => Some(HotkeyEvent::Dismiss),
                    CYCLE_SPEED_ID => Some(HotkeyEvent::CycleRevealSpeed),
                    other => {
                        tracing::debug!(
                            target: "kotoba::hotkey",
                            shortcut_id = other,
                            "ignoring unknown shortcut id from portal"
                        );
                        None
                    }
                };
                let Some(kind) = kind else { continue };
                tracing::info!(target: "kotoba::hotkey", event = ?kind, "wayland hotkey pressed");
                if tx.send(kind).is_err() {
                    tracing::warn!(
                        target: "kotoba::hotkey",
                        "wayland hotkey channel closed, listener exiting"
                    );
                    break;
                }
            }
        });

        Ok(Self {
            rx: Mutex::new(rx),
            _task: Arc::new(task),
        })
    }
}

#[async_trait]
impl HotkeyListener for WaylandHotkeyListener {
    async fn next(&self) -> Option<HotkeyEvent> {
        let mut rx = self.rx.lock().await;
        rx.recv().await
    }
}

// Render `HotkeyCombo` to the XDG "shortcuts" spec format used by the
// `preferred_trigger` field of `NewShortcutInfo`. The portal user may override
// this; we treat it as a hint only.
//
// Format: e.g. `<Ctrl><Shift>t`, `<Super>F1`. See:
// https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.GlobalShortcuts.html
fn combo_to_xdg(combo: &HotkeyCombo) -> String {
    let mut out = String::new();
    let m: Modifiers = combo.modifiers();
    if m.ctrl {
        out.push_str("<Ctrl>");
    }
    if m.alt {
        out.push_str("<Alt>");
    }
    if m.shift {
        out.push_str("<Shift>");
    }
    if m.cmd {
        out.push_str("<Super>");
    }
    let key = match combo.code() {
        Code::Letter(c) => c.to_ascii_lowercase().to_string(),
        Code::Digit(n) => n.to_string(),
        Code::Function(n) => format!("F{n}"),
        Code::Escape => "Escape".to_owned(),
        Code::Space => "space".to_owned(),
        Code::Enter => "Return".to_owned(),
        Code::Tab => "Tab".to_owned(),
    };
    out.push_str(&key);
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn renders_ctrl_shift_t() {
        let combo = HotkeyCombo::parse("Ctrl+Shift+T").unwrap();
        assert_eq!(combo_to_xdg(&combo), "<Ctrl><Shift>t");
    }

    #[test]
    fn renders_cmd_as_super() {
        let combo = HotkeyCombo::parse("Cmd+Shift+T").unwrap();
        assert_eq!(combo_to_xdg(&combo), "<Shift><Super>t");
    }

    #[test]
    fn renders_function_key() {
        let combo = HotkeyCombo::parse("Ctrl+F12").unwrap();
        assert_eq!(combo_to_xdg(&combo), "<Ctrl>F12");
    }

    #[test]
    fn renders_escape() {
        let combo = HotkeyCombo::parse("Ctrl+Shift+Escape").unwrap();
        assert_eq!(combo_to_xdg(&combo), "<Ctrl><Shift>Escape");
    }

    #[test]
    fn renders_digit() {
        let combo = HotkeyCombo::parse("Ctrl+Alt+5").unwrap();
        assert_eq!(combo_to_xdg(&combo), "<Ctrl><Alt>5");
    }
}
