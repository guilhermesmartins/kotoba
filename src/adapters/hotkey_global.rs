use std::sync::Arc;

use async_trait::async_trait;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tokio::sync::{Mutex, mpsc};

use crate::domain::hotkey::{Code, HotkeyCombo};
use crate::ports::hotkey_listener::{HotkeyError, HotkeyEvent, HotkeyListener};

pub struct GlobalHotkeyListener {
    rx: Mutex<mpsc::UnboundedReceiver<HotkeyEvent>>,
    _manager: Arc<GlobalHotKeyManager>,
}

impl GlobalHotkeyListener {
    pub fn new(
        translate: &HotkeyCombo,
        toggle_watch: &HotkeyCombo,
        dismiss: &HotkeyCombo,
        cycle_speed: &HotkeyCombo,
    ) -> Result<Self, HotkeyError> {
        let manager = GlobalHotKeyManager::new()
            .map_err(|e| HotkeyError::Backend(format!("manager: {e}")))?;

        let translate_hk = to_hotkey(translate)?;
        let toggle_watch_hk = to_hotkey(toggle_watch)?;
        let dismiss_hk = to_hotkey(dismiss)?;
        let cycle_speed_hk = to_hotkey(cycle_speed)?;
        let translate_id = translate_hk.id();
        let toggle_watch_id = toggle_watch_hk.id();
        let dismiss_id = dismiss_hk.id();
        let cycle_speed_id = cycle_speed_hk.id();

        manager
            .register(translate_hk)
            .map_err(|e| HotkeyError::AlreadyInUse(format!("translate {translate}: {e}")))?;
        manager
            .register(toggle_watch_hk)
            .map_err(|e| HotkeyError::AlreadyInUse(format!("toggle-watch {toggle_watch}: {e}")))?;
        manager
            .register(dismiss_hk)
            .map_err(|e| HotkeyError::AlreadyInUse(format!("dismiss {dismiss}: {e}")))?;
        manager
            .register(cycle_speed_hk)
            .map_err(|e| HotkeyError::AlreadyInUse(format!("cycle-speed {cycle_speed}: {e}")))?;

        let manager = Arc::new(manager);
        let (tx, rx) = mpsc::unbounded_channel();

        tracing::info!(
            target: "kotoba::hotkey",
            translate = %translate,
            toggle_watch = %toggle_watch,
            dismiss = %dismiss,
            cycle_speed = %cycle_speed,
            "global hotkeys registered"
        );

        std::thread::spawn(move || {
            let receiver = GlobalHotKeyEvent::receiver();
            while let Ok(event) = receiver.recv() {
                if event.state() != HotKeyState::Pressed {
                    continue;
                }
                let kind = if event.id() == translate_id {
                    HotkeyEvent::TranslateNow
                } else if event.id() == toggle_watch_id {
                    HotkeyEvent::ToggleWatch
                } else if event.id() == dismiss_id {
                    HotkeyEvent::Dismiss
                } else if event.id() == cycle_speed_id {
                    HotkeyEvent::CycleRevealSpeed
                } else {
                    continue;
                };
                tracing::info!(target: "kotoba::hotkey", event = ?kind, "hotkey pressed");
                if tx.send(kind).is_err() {
                    tracing::warn!(target: "kotoba::hotkey", "hotkey channel closed, listener exiting");
                    break;
                }
            }
        });

        Ok(Self {
            rx: Mutex::new(rx),
            _manager: manager,
        })
    }
}

#[async_trait]
impl HotkeyListener for GlobalHotkeyListener {
    async fn next(&self) -> Option<HotkeyEvent> {
        let mut rx = self.rx.lock().await;
        rx.recv().await
    }
}

fn to_hotkey(combo: &HotkeyCombo) -> Result<HotKey, HotkeyError> {
    let mut parts: Vec<String> = Vec::new();
    let m = combo.modifiers();
    if m.cmd {
        parts.push("super".into());
    }
    if m.ctrl {
        parts.push("control".into());
    }
    if m.shift {
        parts.push("shift".into());
    }
    if m.alt {
        parts.push("alt".into());
    }
    let code = match combo.code() {
        Code::Letter(c) => format!("Key{c}"),
        Code::Digit(n) => format!("Digit{n}"),
        Code::Function(n) => format!("F{n}"),
        Code::Escape => "Escape".into(),
        Code::Space => "Space".into(),
        Code::Enter => "Enter".into(),
        Code::Tab => "Tab".into(),
    };
    parts.push(code);
    let s = parts.join("+");
    s.parse::<HotKey>()
        .map_err(|e| HotkeyError::Backend(format!("parse {s}: {e}")))
}
