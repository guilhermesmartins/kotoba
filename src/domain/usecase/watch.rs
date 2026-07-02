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
}

impl WatchConfig {
    pub fn lunatranslator_defaults() -> Self {
        Self {
            edit_distance_threshold: 5,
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
}

impl WatchState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.last_ocrd_text = None;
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
            ChangeOutcome::NoChange => return Ok(WatchOutcome::NoChange),
            ChangeOutcome::Changed => {}
        }

        let screenshot = self.capture.capture_primary().await?;
        let text = self.ocr.recognize(screenshot.png_bytes()).await?;

        let text_changed = match &state.last_ocrd_text {
            None => !text.trim().is_empty(),
            Some(prev) => strsim::levenshtein(prev, &text) > self.config.edit_distance_threshold,
        };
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
}
