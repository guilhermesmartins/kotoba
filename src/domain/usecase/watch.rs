use std::sync::Arc;

use crate::domain::screenshot::Screenshot;
use crate::ports::change_detector::{ChangeDetector, ChangeError, ChangeOutcome};
use crate::ports::on_device_ocr::{OnDeviceOcr, OnDeviceOcrError};
use crate::ports::screen_capture::{CaptureError, ScreenCapture};

#[derive(Debug, thiserror::Error)]
pub enum WatchError {
    #[error("capture failed: {0}")]
    Capture(#[from] CaptureError),
    #[error("change detection failed: {0}")]
    Change(#[from] ChangeError),
    #[error("on-device OCR failed: {0}")]
    Ocr(#[from] OnDeviceOcrError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchConfig {
    pub edit_distance_threshold: usize,
    /// A trimmed OCR reading of at most this many characters counts as "no
    /// text on screen" — a couple of stray glyphs are OCR noise, not dialogue.
    pub vanish_max_chars: usize,
    /// Consecutive blank observations required before reporting
    /// `TextVanished`, so a one-tick flash between lines doesn't blank the
    /// subtitle (~1s of grace at the default 500ms poll).
    pub vanish_ticks: usize,
}

impl WatchConfig {
    pub fn lunatranslator_defaults() -> Self {
        Self {
            edit_distance_threshold: 5,
            vanish_max_chars: 2,
            vanish_ticks: 2,
        }
    }
}

impl Default for WatchConfig {
    fn default() -> Self {
        Self::lunatranslator_defaults()
    }
}

#[derive(Debug, Default)]
pub struct WatchState {
    last_ocrd_text: Option<String>,
    /// Consecutive ticks (blank OCR reads or unchanged-after-blank polls)
    /// observing a screen without text.
    consecutive_blank: usize,
    /// Whether text has been on screen since the last vanish report — one
    /// `TextVanished` per dialogue episode.
    had_text: bool,
}

impl WatchState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.last_ocrd_text = None;
        self.consecutive_blank = 0;
        self.had_text = false;
    }
}

/// Whether watching is currently active. Watching starts ON by default; the
/// toggle hotkey flips it at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchSwitch {
    active: bool,
}

impl WatchSwitch {
    pub fn new(active: bool) -> Self {
        Self { active }
    }

    pub fn toggle(&mut self) -> bool {
        self.active = !self.active;
        self.active
    }

    pub fn is_active(&self) -> bool {
        self.active
    }
}

#[derive(Debug)]
pub enum WatchOutcome {
    /// Change detector reports the screen has not changed since last poll.
    NoChange,
    /// Screen changed but OCR'd text is too similar to the last result.
    Unchanged,
    /// Screen changed and the OCR'd text differs enough from the last
    /// result. Carries the exact frame the OCR gate approved so the
    /// translator sees the same pixels — no re-capture race.
    NewText { text: String, screenshot: Screenshot },
    /// The text that was on screen is gone and stayed gone for the
    /// debounce window — the dialogue ended. Reported once per episode; the
    /// subtitle should hide without spending an LLM call.
    TextVanished,
}

pub struct Watch {
    capture: Arc<dyn ScreenCapture>,
    ocr: Arc<dyn OnDeviceOcr>,
    change_detector: Arc<dyn ChangeDetector>,
    config: WatchConfig,
}

impl Watch {
    pub fn new(
        capture: Arc<dyn ScreenCapture>,
        ocr: Arc<dyn OnDeviceOcr>,
        change_detector: Arc<dyn ChangeDetector>,
        config: WatchConfig,
    ) -> Self {
        Self {
            capture,
            ocr,
            change_detector,
            config,
        }
    }

    pub async fn tick(&self, state: &mut WatchState) -> Result<WatchOutcome, WatchError> {
        match self.change_detector.poll().await? {
            ChangeOutcome::NoChange => {
                // A stable screen after a blank read means the text is still
                // gone — the blank observation keeps counting without OCR.
                if state.consecutive_blank > 0 {
                    return Ok(self.observe_blank(state));
                }
                return Ok(WatchOutcome::NoChange);
            }
            ChangeOutcome::Changed => {}
        }

        let screenshot = self.capture.capture_primary().await?;
        let text = self.ocr.recognize(screenshot.png_bytes()).await?;

        if text.trim().chars().count() <= self.config.vanish_max_chars {
            state.last_ocrd_text = Some(text);
            let outcome = self.observe_blank(state);
            return Ok(match outcome {
                WatchOutcome::NoChange => WatchOutcome::Unchanged,
                WatchOutcome::Unchanged
                | WatchOutcome::TextVanished
                | WatchOutcome::NewText { .. } => outcome,
            });
        }

        state.consecutive_blank = 0;
        let text_changed = match &state.last_ocrd_text {
            None => true,
            Some(prev) => strsim::levenshtein(prev, &text) > self.config.edit_distance_threshold,
        };
        state.had_text = true;
        state.last_ocrd_text = Some(text.clone());

        if text_changed {
            tracing::info!(
                target: "kotoba::watch",
                chars = text.chars().count(),
                "new text detected"
            );
            Ok(WatchOutcome::NewText { text, screenshot })
        } else {
            Ok(WatchOutcome::Unchanged)
        }
    }

    /// One more tick without text on screen. Counts toward the vanish
    /// debounce while a dialogue episode is open; reports `TextVanished`
    /// exactly once when the threshold is reached, `NoChange` when there is
    /// nothing to vanish.
    fn observe_blank(&self, state: &mut WatchState) -> WatchOutcome {
        if !state.had_text {
            return WatchOutcome::NoChange;
        }
        state.consecutive_blank += 1;
        if state.consecutive_blank >= self.config.vanish_ticks {
            state.had_text = false;
            state.consecutive_blank = 0;
            tracing::info!(target: "kotoba::watch", "text vanished from screen");
            return WatchOutcome::TextVanished;
        }
        WatchOutcome::Unchanged
    }
}
