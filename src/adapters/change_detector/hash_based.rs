use std::sync::Arc;

use async_trait::async_trait;
use parking_lot::Mutex;

use crate::ports::change_detector::{ChangeDetector, ChangeError, ChangeOutcome};
use crate::ports::perceptual_hasher::{PerceptualHash, PerceptualHasher};
use crate::ports::screen_capture::ScreenCapture;

#[derive(Debug, Clone, Copy)]
pub struct HashChangeConfig {
    pub stability_distance: u32,
}

impl HashChangeConfig {
    pub fn lunatranslator_defaults() -> Self {
        Self {
            stability_distance: 5,
        }
    }
}

impl Default for HashChangeConfig {
    fn default() -> Self {
        Self::lunatranslator_defaults()
    }
}

pub struct HashChangeDetector {
    capture: Arc<dyn ScreenCapture>,
    hasher: Arc<dyn PerceptualHasher>,
    config: HashChangeConfig,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Hash of the last frame we polled, regardless of outcome. Drives the
    /// frame-stability gate: rapid bursts of motion that haven't settled
    /// don't trigger OCR.
    last_frame_hash: Option<PerceptualHash>,
    /// Hash of the frame at the moment we last reported `Changed`. Drives
    /// the post-OCR consistency gate: a screen that animates back to a
    /// state we've already OCR'd does not re-trigger OCR.
    last_changed_hash: Option<PerceptualHash>,
}

impl HashChangeDetector {
    pub fn new(
        capture: Arc<dyn ScreenCapture>,
        hasher: Arc<dyn PerceptualHasher>,
        config: HashChangeConfig,
    ) -> Self {
        Self {
            capture,
            hasher,
            config,
            state: Mutex::new(State::default()),
        }
    }
}

#[async_trait]
impl ChangeDetector for HashChangeDetector {
    async fn poll(&self) -> Result<ChangeOutcome, ChangeError> {
        let screenshot = self
            .capture
            .capture_primary()
            .await
            .map_err(|e| ChangeError::Backend(format!("capture: {e}")))?;
        let current = self
            .hasher
            .hash(screenshot.png_bytes())
            .map_err(|e| ChangeError::Backend(format!("hash: {e}")))?;

        let mut state = self.state.lock();
        // Two-gate cascade mirroring the original LunaTranslator design:
        // gate (a) stability — close to the previous frame, screen is idle;
        // gate (b) consistency — close to the frame we last OCR'd, the
        // animation has cycled back to known content and re-OCR would waste work.
        // The DXGI path bypasses both because dirty rects are authoritative.
        let close_to_prev = match &state.last_frame_hash {
            None => false,
            Some(prev) => {
                let d = self
                    .hasher
                    .distance(&current, prev)
                    .map_err(|e| ChangeError::Backend(format!("distance prev: {e}")))?;
                d <= self.config.stability_distance
            }
        };
        let close_to_last_changed = match &state.last_changed_hash {
            None => false,
            Some(prev) => {
                let d = self
                    .hasher
                    .distance(&current, prev)
                    .map_err(|e| ChangeError::Backend(format!("distance changed: {e}")))?;
                d <= self.config.stability_distance
            }
        };
        let first_frame = state.last_frame_hash.is_none();
        let outcome = if first_frame || close_to_prev || close_to_last_changed {
            ChangeOutcome::NoChange
        } else {
            ChangeOutcome::Changed
        };
        match &outcome {
            ChangeOutcome::NoChange => {}
            ChangeOutcome::Changed => {
                state.last_changed_hash = Some(current.clone());
            }
        }
        state.last_frame_hash = Some(current);
        Ok(outcome)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    use crate::domain::screenshot::Screenshot;
    use crate::ports::perceptual_hasher::HashError;
    use crate::ports::screen_capture::CaptureError;

    /// Capture that hands back screenshots tagged with the marker byte from a queue.
    /// The marker is encoded as the first PNG byte so the test hasher can
    /// derive a deterministic, easily-comparable hash.
    #[derive(Debug, Default)]
    struct QueueCapture {
        queue: Mutex<Vec<u8>>,
    }

    impl QueueCapture {
        fn new(markers: &[u8]) -> Self {
            Self {
                queue: Mutex::new(markers.to_vec()),
            }
        }
    }

    #[async_trait]
    impl ScreenCapture for QueueCapture {
        async fn capture_primary(&self) -> Result<Screenshot, CaptureError> {
            let mut q = self.queue.lock();
            if q.is_empty() {
                return Err(CaptureError::Backend("queue empty".into()));
            }
            let marker = q.remove(0);
            Screenshot::new(vec![marker; 16], 16, 16)
                .map_err(|e| CaptureError::Backend(format!("test: {e}")))
        }
    }

    /// Hasher: hash = first byte of the input; distance = absolute difference.
    /// Deterministic, easy to reason about: marker 10 vs 12 → distance 2.
    struct ByteHasher;

    impl PerceptualHasher for ByteHasher {
        fn hash(&self, png_bytes: &[u8]) -> Result<PerceptualHash, HashError> {
            let marker = png_bytes.first().copied().unwrap_or(0);
            Ok(PerceptualHash::from_bytes(vec![marker]))
        }

        fn distance(&self, a: &PerceptualHash, b: &PerceptualHash) -> Result<u32, HashError> {
            let aa = a.as_bytes().first().copied().unwrap_or(0);
            let bb = b.as_bytes().first().copied().unwrap_or(0);
            Ok(aa.abs_diff(bb) as u32)
        }
    }

    fn detector(markers: &[u8]) -> HashChangeDetector {
        let capture: Arc<dyn ScreenCapture> = Arc::new(QueueCapture::new(markers));
        let hasher: Arc<dyn PerceptualHasher> = Arc::new(ByteHasher);
        HashChangeDetector::new(
            capture,
            hasher,
            HashChangeConfig {
                stability_distance: 5,
            },
        )
    }

    #[tokio::test]
    async fn first_poll_is_nochange_because_baseline_is_unknown() {
        let d = detector(&[10]);
        assert!(matches!(d.poll().await.unwrap(), ChangeOutcome::NoChange));
    }

    #[tokio::test]
    async fn poll_stable_within_threshold_returns_nochange() {
        // Markers 10 -> 12: distance 2 <= 5, stability gate trips.
        let d = detector(&[10, 12]);
        d.poll().await.unwrap();
        assert!(matches!(d.poll().await.unwrap(), ChangeOutcome::NoChange));
    }

    #[tokio::test]
    async fn poll_beyond_threshold_returns_changed() {
        // Markers 10 -> 100: distance 90 > 5, screen changed.
        let d = detector(&[10, 100]);
        d.poll().await.unwrap();
        let r = d.poll().await.unwrap();
        assert!(matches!(r, ChangeOutcome::Changed));
    }

    /// Animated screens: once text appears (Changed) and the next frame
    /// shows the same text panel with minor motion (still close to the
    /// last Changed state), the consistency gate suppresses re-OCR. Without
    /// the second gate this frame would re-fire OCR every poll while the
    /// text remains on screen.
    #[tokio::test]
    async fn second_changed_frame_close_to_last_changed_is_suppressed() {
        // 10 (baseline) -> 100 (text appears, OCR fires) -> 102 (text still
        // on screen, slight noise; close to last_changed=100, distance 2 <= 5).
        let d = detector(&[10, 100, 102]);
        let _ = d.poll().await.unwrap();
        let r1 = d.poll().await.unwrap();
        match r1 {
            ChangeOutcome::Changed => {}
            ChangeOutcome::NoChange => panic!("expected Changed when text first appears"),
        }
        let r2 = d.poll().await.unwrap();
        assert!(
            matches!(r2, ChangeOutcome::NoChange),
            "expected NoChange when next frame is close to last_changed_hash"
        );
    }

    /// The literal user-described scenario: frame settles back to a
    /// previously-OCR'd state. Sequence: baseline -> text appears
    /// (Changed) -> different scene (Changed) -> text reappears matching
    /// the previously-OCR'd panel. last_changed_hash now holds the second
    /// Changed state's hash, so the return to the first text panel is far
    /// from BOTH gates and is correctly reported as Changed (a genuinely
    /// new render that needs OCR). This documents the boundary: the gate
    /// only suppresses the IMMEDIATELY PRECEDING Changed state, matching
    /// the original LunaTranslator behavior — not a full history.
    #[tokio::test]
    async fn return_to_older_changed_state_is_not_suppressed() {
        let d = detector(&[10, 100, 200, 100]);
        let _ = d.poll().await.unwrap(); // baseline
        let _ = d.poll().await.unwrap(); // 10 -> 100: Changed
        let _ = d.poll().await.unwrap(); // 100 -> 200: Changed (last_changed now 200)
        let r3 = d.poll().await.unwrap();
        // 200 -> 100: far from prev (200) AND far from last_changed (200).
        // Reported as Changed — this is correct: the user has switched
        // contexts back and the new content needs OCR even if it was
        // previously OCR'd in an older session.
        match r3 {
            ChangeOutcome::Changed => {}
            ChangeOutcome::NoChange => panic!("expected Changed on return to older state"),
        }
    }
}
