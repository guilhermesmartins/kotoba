use std::sync::Once;

use crate::domain::game_context::{GameContext, ProcessName, WindowTitle};
use crate::ports::game_context_probe::{GameContextError, GameContextProbe};

/// Focused-window probe via `active-win-pos-rs`. Platform notes: on macOS
/// the window title needs the Screen Recording permission the capture
/// already requires; on Wayland there is no protocol for this at all and
/// the probe permanently degrades to `Ok(None)`.
#[derive(Debug)]
pub struct ActiveWinProbe {
    warn_once: Once,
}

impl Default for ActiveWinProbe {
    fn default() -> Self {
        Self {
            warn_once: Once::new(),
        }
    }
}

impl ActiveWinProbe {
    pub fn new() -> Self {
        Self::default()
    }
}

impl GameContextProbe for ActiveWinProbe {
    fn current(&self) -> Result<Option<GameContext>, GameContextError> {
        let window = match active_win_pos_rs::get_active_window() {
            Ok(w) => w,
            Err(()) => {
                self.warn_once.call_once(|| {
                    tracing::warn!(
                        target: "kotoba::game_context",
                        "cannot identify the focused window on this platform; \
translating without game context"
                    );
                });
                return Ok(None);
            }
        };
        let process_raw = if window.app_name.trim().is_empty() {
            window
                .process_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            window.app_name.clone()
        };
        let process = ProcessName::new(&process_raw).ok();
        let title = WindowTitle::new(&window.title).ok();
        match GameContext::new(process, title) {
            Ok(context) => Ok(Some(context)),
            Err(_) => Ok(None),
        }
    }
}
