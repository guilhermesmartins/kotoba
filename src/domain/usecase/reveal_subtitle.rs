use std::sync::Arc;
use std::time::Duration;

use crate::domain::overlay_frame::OverlayFrame;
use crate::domain::subtitle::{DialogueText, OriginalText, SpeakerName, Subtitle};
use crate::domain::typewriter::{Typewriter, TypewriterSpeed};
use crate::ports::dialogue_translator::PartialDialogue;
use crate::ports::subtitle_renderer::{RenderError, SubtitleRenderer};

/// Pure reveal state machine: absorbs streamed partials and the final
/// subtitle, advances the typewriter, and renders a frame only when the
/// visible output actually changed. The async ticker that drives it lives in
/// the `translate_dialogue` use case; this stays timer-free and unit-testable.
pub struct RevealEngine {
    renderer: Arc<dyn SubtitleRenderer>,
    typewriter: Typewriter,
    speaker: Option<SpeakerName>,
    original: Option<OriginalText>,
    viewport_w: u32,
    viewport_h: u32,
    show_original: bool,
    dirty: bool,
}

impl RevealEngine {
    pub fn new(
        renderer: Arc<dyn SubtitleRenderer>,
        viewport_w: u32,
        viewport_h: u32,
        speed: TypewriterSpeed,
        show_original: bool,
    ) -> Self {
        Self {
            renderer,
            typewriter: Typewriter::start(speed),
            speaker: None,
            original: None,
            viewport_w,
            viewport_h,
            show_original,
            dirty: false,
        }
    }

    pub fn absorb_partial(&mut self, partial: &PartialDialogue) {
        if let Some(raw) = &partial.speaker
            && let Ok(name) = SpeakerName::new(raw)
            && self.speaker.as_ref() != Some(&name)
        {
            self.speaker = Some(name);
            self.dirty = true;
        }
        if let Some(raw) = &partial.original
            && let Ok(text) = OriginalText::new(raw)
            && self.original.as_ref() != Some(&text)
        {
            self.original = Some(text);
            self.dirty = true;
        }
        if partial.translation_so_far != self.typewriter.target_text() {
            self.typewriter.feed(&partial.translation_so_far);
            self.dirty = true;
        }
    }

    pub fn absorb_final(&mut self, subtitle: &Subtitle) {
        self.speaker = subtitle.speaker().cloned();
        self.original = subtitle.original().cloned();
        self.typewriter.feed(subtitle.dialogue().as_str());
        self.typewriter.finalize();
        self.dirty = true;
    }

    /// Advance the typewriter by `elapsed` and render if anything visible
    /// changed. `Ok(None)` means the previous frame is still correct.
    pub fn tick(&mut self, elapsed: Duration) -> Result<Option<OverlayFrame>, RenderError> {
        let before = self.typewriter.progress();
        let progress = self.typewriter.advance(elapsed);
        if !self.dirty && progress == before {
            return Ok(None);
        }

        let Ok(dialogue) = DialogueText::new(self.typewriter.target_text()) else {
            return Ok(None);
        };
        let subtitle = Subtitle::builder()
            .maybe_speaker(self.speaker.clone())
            .dialogue(dialogue)
            .maybe_original(self.original.clone())
            .build();
        let frame = self.renderer.render(
            self.viewport_w,
            self.viewport_h,
            &subtitle,
            progress,
            self.show_original,
        )?;
        self.dirty = false;
        Ok(Some(frame))
    }

    pub fn is_complete(&self) -> bool {
        self.typewriter.is_complete()
    }
}
