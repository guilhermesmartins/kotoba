use crate::domain::language::LanguageCode;
use crate::domain::subtitle::{DialogueText, Subtitle};

/// What a transcript line turned out to be under revision: someone speaking,
/// or the game's chrome — a menu item, a button prompt, an ability name —
/// which no flashcard should be made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineVerdict {
    Dialogue,
    Noise,
}

/// One line of a play session as the player saw it: the subtitle with all its
/// translations, plus the language the original text was written in — the
/// subtitle itself knows its original's text but not its language.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptEntry {
    source_language: LanguageCode,
    subtitle: Subtitle,
}

impl TranscriptEntry {
    pub fn new(source_language: LanguageCode, subtitle: Subtitle) -> Self {
        Self {
            source_language,
            subtitle,
        }
    }

    pub fn source_language(&self) -> &LanguageCode {
        &self.source_language
    }

    pub fn subtitle(&self) -> &Subtitle {
        &self.subtitle
    }

    /// The line as `language` wrote it: the original for the source language,
    /// a translation otherwise, `None` when this entry never saw that
    /// language — the line then simply yields no card for that direction.
    pub fn text_in(&self, language: &LanguageCode) -> Option<DialogueText> {
        if language == &self.source_language {
            let original = self.subtitle.original()?;
            return DialogueText::new(original.as_str()).ok();
        }
        self.subtitle
            .translations()
            .for_language(language)
            .map(|line| line.text().clone())
    }

    /// What makes two entries "the same line" across a session: the original
    /// when it was recorded, the primary translation otherwise.
    pub fn identity(&self) -> &str {
        match self.subtitle.original() {
            Some(original) => original.as_str(),
            None => self.subtitle.dialogue().as_str(),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::domain::subtitle::{OriginalText, TranslatedLine, Translations};

    fn entry() -> TranscriptEntry {
        let translations = Translations::new(vec![
            TranslatedLine::new(
                LanguageCode::english(),
                DialogueText::new("Hello").unwrap(),
            ),
            TranslatedLine::new(
                LanguageCode::new("ru").unwrap(),
                DialogueText::new("Привет").unwrap(),
            ),
        ])
        .unwrap();
        let subtitle = Subtitle::builder()
            .translations(translations)
            .original(OriginalText::new("こんにちは").unwrap())
            .build();
        TranscriptEntry::new(LanguageCode::japanese(), subtitle)
    }

    #[test]
    fn the_source_language_reads_the_original() {
        assert_eq!(
            entry().text_in(&LanguageCode::japanese()).unwrap().as_str(),
            "こんにちは"
        );
    }

    #[test]
    fn a_target_language_reads_its_translation() {
        assert_eq!(
            entry()
                .text_in(&LanguageCode::new("ru").unwrap())
                .unwrap()
                .as_str(),
            "Привет"
        );
    }

    #[test]
    fn an_unseen_language_reads_nothing() {
        assert!(entry().text_in(&LanguageCode::new("de").unwrap()).is_none());
    }

    #[test]
    fn identity_is_the_original_when_recorded() {
        assert_eq!(entry().identity(), "こんにちは");
    }

    #[test]
    fn identity_falls_back_to_the_primary_translation() {
        let subtitle = Subtitle::builder()
            .translations(Translations::single(TranslatedLine::new(
                LanguageCode::english(),
                DialogueText::new("Hello").unwrap(),
            )))
            .build();
        let e = TranscriptEntry::new(LanguageCode::japanese(), subtitle);
        assert_eq!(e.identity(), "Hello");
        assert!(e.text_in(&LanguageCode::japanese()).is_none());
    }
}
