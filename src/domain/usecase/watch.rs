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
    /// `TextVanished`, so a flash between lines doesn't blank the subtitle.
    /// Derive it with [`WatchConfig::with_hide_delay`] rather than setting a
    /// raw count, so the grace period stays a wall-clock duration when the
    /// poll interval changes.
    pub vanish_ticks: usize,
    /// Consecutive readings of the same text required before it is worth
    /// spending an API call on. An animated background makes OCR jitter, and
    /// every jitter used to fire a request that the next one cancelled — paid
    /// for, never shown. `1` translates on first sight, as before.
    pub settle_ticks: usize,
}

impl WatchConfig {
    pub fn lunatranslator_defaults() -> Self {
        Self {
            edit_distance_threshold: 5,
            vanish_max_chars: 2,
            vanish_ticks: 2,
            settle_ticks: 1,
        }
    }

    /// How long the text must hold still before it is translated, in time
    /// rather than polls. Zero keeps the old behaviour: translate the moment
    /// the text changes.
    pub fn with_settle_delay(self, settle_delay_ms: u64, poll_interval_ms: u64) -> Self {
        if settle_delay_ms == 0 {
            return Self {
                settle_ticks: 1,
                ..self
            };
        }
        let interval = poll_interval_ms.max(1);
        // One reading to see it, then enough more to cover the delay.
        let ticks = 1 + settle_delay_ms.div_ceil(interval);
        Self {
            settle_ticks: usize::try_from(ticks).unwrap_or(usize::MAX),
            ..self
        }
    }

    /// How long the band stays up after the text leaves the screen, expressed
    /// in time rather than polls. Rounds up so the grace is never shorter
    /// than asked, and never drops below one tick — a zero-tick debounce
    /// would blank the band on a single flicker between lines.
    pub fn with_hide_delay(self, hide_delay_ms: u64, poll_interval_ms: u64) -> Self {
        let interval = poll_interval_ms.max(1);
        let ticks = hide_delay_ms.div_ceil(interval).max(1);
        Self {
            vanish_ticks: usize::try_from(ticks).unwrap_or(usize::MAX),
            ..self
        }
    }
}

impl Default for WatchConfig {
    fn default() -> Self {
        Self::lunatranslator_defaults()
    }
}

/// A line waiting out the settle threshold, paired with the exact frame the
/// OCR gate approved so a later no-change poll — which captures nothing —
/// can still hand the translator the pixels it vouched for.
#[derive(Debug)]
struct SettlingLine {
    text: String,
    screenshot: Screenshot,
}

#[derive(Debug, Default)]
pub struct WatchState {
    last_ocrd_text: Option<String>,
    /// The reading last reported as `NewText`. A settled sighting within the
    /// edit-distance threshold of this is the same line still on screen;
    /// re-reporting it would cancel the in-flight translation on every poll
    /// of an animated scene and the subtitle would never appear. Cleared when
    /// the text vanishes, so the next episode translates fresh.
    last_reported_text: Option<String>,
    /// Consecutive ticks (blank OCR reads or unchanged-after-blank polls)
    /// observing a screen without text.
    consecutive_blank: usize,
    /// Consecutive readings that agreed with each other — how long the text
    /// has been holding still.
    stable_ticks: usize,
    /// Whether text has been on screen since the last vanish report — one
    /// `TextVanished` per dialogue episode.
    had_text: bool,
    /// The line awaiting its settle threshold, if any.
    settling: Option<SettlingLine>,
}

impl WatchState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.last_ocrd_text = None;
        self.last_reported_text = None;
        self.consecutive_blank = 0;
        self.stable_ticks = 0;
        self.had_text = false;
        self.settling = None;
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
                return Ok(self.observe_still_screen(state));
            }
            ChangeOutcome::Changed => {}
        }

        let screenshot = self.capture.capture_primary().await?;
        let text = self.ocr.recognize(screenshot.png_bytes()).await?;

        if text.trim().chars().count() <= self.config.vanish_max_chars {
            state.last_ocrd_text = Some(text);
            state.settling = None;
            let outcome = self.observe_blank(state);
            return Ok(match outcome {
                WatchOutcome::NoChange => WatchOutcome::Unchanged,
                WatchOutcome::Unchanged
                | WatchOutcome::TextVanished
                | WatchOutcome::NewText { .. } => outcome,
            });
        }

        state.consecutive_blank = 0;
        let agrees_with_last_reading = match &state.last_ocrd_text {
            None => false,
            Some(prev) => strsim::levenshtein(prev, &text) <= self.config.edit_distance_threshold,
        };
        state.stable_ticks = if agrees_with_last_reading {
            state.stable_ticks.saturating_add(1)
        } else {
            1
        };
        state.had_text = true;
        state.last_ocrd_text = Some(text.clone());

        if state.stable_ticks < self.config.settle_ticks {
            tracing::debug!(
                target: "kotoba::watch",
                stable = state.stable_ticks,
                needed = self.config.settle_ticks,
                "text still settling; not translating yet"
            );
            state.settling = Some(SettlingLine { text, screenshot });
            return Ok(WatchOutcome::Unchanged);
        }

        state.settling = None;
        if self.already_reported(state, &text) {
            return Ok(WatchOutcome::Unchanged);
        }
        state.last_reported_text = Some(text.clone());
        tracing::info!(
            target: "kotoba::watch",
            chars = text.chars().count(),
            "new text detected"
        );
        Ok(WatchOutcome::NewText { text, screenshot })
    }

    /// Whether this reading is the line already sent for translation. Fuzzy
    /// on purpose: OCR of the same pixels jitters between near-identical
    /// variants, and an exact comparison would ping-pong a report per
    /// variant. A reading the watcher cannot tell apart from the reported
    /// one is the reported one.
    fn already_reported(&self, state: &WatchState, text: &str) -> bool {
        match &state.last_reported_text {
            None => false,
            Some(reported) => {
                strsim::levenshtein(reported, text) <= self.config.edit_distance_threshold
            }
        }
    }

    /// A poll with no pixel change is the strongest settle evidence there
    /// is: the line did not merely read the same, it did not move at all.
    /// Without this, a line that appears and then holds perfectly still
    /// never earns its second reading — OCR only runs on changed frames —
    /// and the subtitle never shows.
    fn observe_still_screen(&self, state: &mut WatchState) -> WatchOutcome {
        let Some(settling) = state.settling.take() else {
            return WatchOutcome::NoChange;
        };
        state.stable_ticks = state.stable_ticks.saturating_add(1);
        if state.stable_ticks < self.config.settle_ticks {
            tracing::debug!(
                target: "kotoba::watch",
                stable = state.stable_ticks,
                needed = self.config.settle_ticks,
                "text still settling; not translating yet"
            );
            state.settling = Some(settling);
            return WatchOutcome::Unchanged;
        }
        if self.already_reported(state, &settling.text) {
            return WatchOutcome::Unchanged;
        }
        state.last_reported_text = Some(settling.text.clone());
        tracing::info!(
            target: "kotoba::watch",
            chars = settling.text.chars().count(),
            "new text detected"
        );
        WatchOutcome::NewText {
            text: settling.text,
            screenshot: settling.screenshot,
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
            state.last_reported_text = None;
            tracing::info!(target: "kotoba::watch", "text vanished from screen");
            return WatchOutcome::TextVanished;
        }
        WatchOutcome::Unchanged
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_two_second_grace_at_the_default_poll_is_four_ticks() {
        let c = WatchConfig::default().with_hide_delay(2000, 500);
        assert_eq!(c.vanish_ticks, 4);
    }

    #[test]
    fn the_grace_is_never_shorter_than_asked() {
        // 2000ms of grace cannot be honoured in 2 polls of 700ms, so round up.
        let c = WatchConfig::default().with_hide_delay(2000, 700);
        assert_eq!(c.vanish_ticks, 3);
        assert!(c.vanish_ticks as u64 * 700 >= 2000);
    }

    #[test]
    fn a_slow_poll_still_waits_one_whole_tick() {
        let c = WatchConfig::default().with_hide_delay(100, 5000);
        assert_eq!(c.vanish_ticks, 1);
    }

    #[test]
    fn a_zero_delay_never_blanks_on_a_single_flicker() {
        let c = WatchConfig::default().with_hide_delay(0, 500);
        assert_eq!(c.vanish_ticks, 1);
    }

    #[test]
    fn a_zero_interval_cannot_divide_by_zero() {
        let c = WatchConfig::default().with_hide_delay(2000, 0);
        assert_eq!(c.vanish_ticks, 2000);
    }

    #[test]
    fn a_half_second_settle_at_the_default_poll_needs_two_readings() {
        let c = WatchConfig::default().with_settle_delay(500, 500);
        assert_eq!(c.settle_ticks, 2);
    }

    #[test]
    fn a_zero_settle_translates_on_first_sight() {
        let c = WatchConfig::default().with_settle_delay(0, 500);
        assert_eq!(c.settle_ticks, 1);
    }

    #[test]
    fn a_longer_settle_needs_proportionally_more_readings() {
        assert_eq!(
            WatchConfig::default().with_settle_delay(1500, 500).settle_ticks,
            4
        );
    }

    #[test]
    fn settle_and_hide_delays_do_not_clobber_each_other() {
        let c = WatchConfig::default()
            .with_hide_delay(2000, 500)
            .with_settle_delay(500, 500);
        assert_eq!(c.vanish_ticks, 4);
        assert_eq!(c.settle_ticks, 2);
    }

    #[test]
    fn the_other_thresholds_are_left_alone() {
        let base = WatchConfig::default();
        let c = base.with_hide_delay(2000, 500);
        assert_eq!(c.edit_distance_threshold, base.edit_distance_threshold);
        assert_eq!(c.vanish_max_chars, base.vanish_max_chars);
    }
}
