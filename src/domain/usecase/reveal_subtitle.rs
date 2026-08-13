use std::sync::Arc;
use std::time::Duration;

use crate::domain::language::LanguageCode;
use crate::domain::overlay_frame::OverlayFrame;
use crate::domain::subtitle::{
    DialogueText, OriginalText, SpeakerName, Subtitle, TranslatedLine, Translations,
};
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
    /// The language the typewriter is revealing. Only this one streams; the
    /// rest arrive whole with the final response.
    primary_language: LanguageCode,
    secondary: Vec<TranslatedLine>,
    /// What the band is already showing. While the incoming line still looks
    /// like this one, nothing is rendered — retyping a line the reader is
    /// mid-way through is worse than leaving it alone.
    displayed: Option<Subtitle>,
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
        primary_language: LanguageCode,
        displayed: Option<Subtitle>,
    ) -> Self {
        Self {
            renderer,
            typewriter: Typewriter::start(speed),
            speaker: None,
            original: None,
            primary_language,
            secondary: Vec::new(),
            displayed,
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
        self.original = subtitle.original().cloned();
        let translations = subtitle.translations();
        self.primary_language = translations.primary().language().clone();
        self.speaker = translations.primary().speaker().cloned();
        self.secondary = translations.iter().skip(1).cloned().collect();
        self.typewriter.feed(subtitle.dialogue().as_str());
        self.typewriter.finalize();
        self.dirty = true;
    }

    /// Whether the band already shows what this reveal is producing.
    ///
    /// While the stream is still arriving only a contradiction counts — a
    /// speaker or original that differs, or text that is no longer a prefix
    /// of the displayed line. Once the stream finalizes everything is known,
    /// so nothing short of an exact match holds the band.
    fn already_on_screen(&self) -> bool {
        let Some(displayed) = &self.displayed else {
            return false;
        };
        if let Some(speaker) = &self.speaker
            && displayed.speaker() != Some(speaker)
        {
            return false;
        }
        if let Some(original) = &self.original
            && displayed.original() != Some(original)
        {
            return false;
        }
        let incoming = self.typewriter.target_text();
        let shown = displayed.dialogue().as_str();
        if !self.typewriter.is_finalized() {
            return shown.starts_with(incoming);
        }
        if incoming != shown || self.speaker.as_ref() != displayed.speaker() {
            return false;
        }
        let shown_secondary: Vec<&TranslatedLine> = displayed.translations().iter().skip(1).collect();
        shown_secondary.len() == self.secondary.len()
            && shown_secondary
                .into_iter()
                .zip(self.secondary.iter())
                .all(|(shown, incoming)| shown == incoming)
    }

    /// Advance the typewriter by `elapsed` and render if anything visible
    /// changed. `Ok(None)` means the previous frame is still correct.
    pub fn tick(&mut self, elapsed: Duration) -> Result<Option<OverlayFrame>, RenderError> {
        let before = self.typewriter.progress();
        let progress = self.typewriter.advance(elapsed);
        // `dirty` is deliberately left set: if the line later diverges, that
        // pending change still has to be drawn.
        if self.already_on_screen() {
            return Ok(None);
        }
        if !self.dirty && progress == before {
            return Ok(None);
        }

        let Ok(dialogue) = DialogueText::new(self.typewriter.target_text()) else {
            return Ok(None);
        };
        let primary = TranslatedLine::new(self.primary_language.clone(), dialogue)
            .with_speaker(self.speaker.clone());
        let mut lines = vec![primary];
        lines.extend(self.secondary.iter().cloned());
        let Ok(translations) = Translations::new(lines) else {
            return Ok(None);
        };
        let subtitle = Subtitle::builder()
            .translations(translations)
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
