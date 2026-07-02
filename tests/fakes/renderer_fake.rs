use std::sync::Mutex;

use kotoba::domain::overlay_frame::OverlayFrame;
use kotoba::domain::subtitle::Subtitle;
use kotoba::domain::typewriter::RevealProgress;
use kotoba::ports::subtitle_renderer::{RenderError, SubtitleRenderer};

#[derive(Debug, Clone)]
pub struct RenderCall {
    pub speaker: Option<String>,
    pub dialogue: String,
    pub original: Option<String>,
    pub revealed: usize,
    pub show_original: bool,
}

#[derive(Debug, Default)]
pub struct FakeSubtitleRenderer {
    calls: Mutex<Vec<RenderCall>>,
}

impl FakeSubtitleRenderer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn calls(&self) -> Vec<RenderCall> {
        self.calls
            .lock()
            .expect("fake renderer mutex poisoned")
            .clone()
    }

    pub fn call_count(&self) -> usize {
        self.calls
            .lock()
            .expect("fake renderer mutex poisoned")
            .len()
    }
}

impl SubtitleRenderer for FakeSubtitleRenderer {
    fn render(
        &self,
        viewport_w: u32,
        viewport_h: u32,
        subtitle: &Subtitle,
        revealed: RevealProgress,
        show_original: bool,
    ) -> Result<OverlayFrame, RenderError> {
        {
            let mut calls = self.calls.lock().expect("fake renderer mutex poisoned");
            calls.push(RenderCall {
                speaker: subtitle.speaker().map(|s| s.as_str().to_owned()),
                dialogue: subtitle.dialogue().as_str().to_owned(),
                original: subtitle.original().map(|o| o.as_str().to_owned()),
                revealed: revealed.get(),
                show_original,
            });
        }
        let len = (viewport_w as usize) * (viewport_h as usize) * 4;
        OverlayFrame::new(vec![0u8; len], viewport_w, viewport_h)
            .map_err(|e| RenderError::Internal(format!("{e}")))
    }
}
