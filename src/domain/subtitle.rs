use crate::domain::error::DomainError;
use crate::domain::language::LanguageCode;

const MAX_SPEAKER_CHARS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpeakerName(String);

impl SpeakerName {
    pub fn new(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DomainError::EmptySpeakerName);
        }
        let chars = trimmed.chars().count();
        if chars > MAX_SPEAKER_CHARS {
            return Err(DomainError::SpeakerNameTooLong(chars));
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DialogueText(String);

impl DialogueText {
    pub fn new(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DomainError::EmptyDialogueText);
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// True when this "translation" merely repeats the text already on
    /// screen. kotoba reads the original off the screen, so a line that comes
    /// back unchanged — a frame already in the target language, or a proper
    /// noun the model passed through — adds nothing the reader cannot see.
    pub fn echoes(&self, original: &OriginalText) -> bool {
        normalize(&self.0) == normalize(&original.0)
    }
}

/// Case- and whitespace-insensitive, so "Press START" and "press  start"
/// count as the same text. Line breaks are whitespace here: the model is
/// asked to preserve them in `original_text` but may wrap the translation
/// differently.
fn normalize(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OriginalText(String);

impl OriginalText {
    pub fn new(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DomainError::EmptyOriginalText);
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One rendered line: the dialogue in a single target language, with the
/// speaker's name rendered in that same language. A Japanese name tag is as
/// unreadable as the line under it, so the name travels per-language rather
/// than once for the whole subtitle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslatedLine {
    language: LanguageCode,
    speaker: Option<SpeakerName>,
    text: DialogueText,
}

impl TranslatedLine {
    pub fn new(language: LanguageCode, text: DialogueText) -> Self {
        Self {
            language,
            speaker: None,
            text,
        }
    }

    pub fn with_speaker(mut self, speaker: Option<SpeakerName>) -> Self {
        self.speaker = speaker;
        self
    }

    pub fn language(&self) -> &LanguageCode {
        &self.language
    }

    pub fn speaker(&self) -> Option<&SpeakerName> {
        self.speaker.as_ref()
    }

    pub fn text(&self) -> &DialogueText {
        &self.text
    }
}

/// A subtitle's translations, ordered as the user configured their target
/// languages. Non-empty by construction: a subtitle with nothing to say is
/// not a subtitle, it is a no-dialogue frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Translations {
    primary: TranslatedLine,
    rest: Vec<TranslatedLine>,
}

impl Translations {
    pub fn new(lines: Vec<TranslatedLine>) -> Result<Self, DomainError> {
        let mut lines = lines.into_iter();
        let Some(primary) = lines.next() else {
            return Err(DomainError::EmptyTranslations);
        };
        Ok(Self {
            primary,
            rest: lines.collect(),
        })
    }

    pub fn single(line: TranslatedLine) -> Self {
        Self {
            primary: line,
            rest: Vec::new(),
        }
    }

    /// Name the speaker on the lead line, leaving the others as they are.
    pub fn with_primary_speaker(mut self, speaker: Option<SpeakerName>) -> Self {
        self.primary = self.primary.with_speaker(speaker);
        self
    }

    /// The line the typewriter reveals and the band leads with. Total by
    /// construction — the primary is a field, not the head of a maybe-empty
    /// vector.
    pub fn primary(&self) -> &TranslatedLine {
        &self.primary
    }

    pub fn iter(&self) -> impl Iterator<Item = &TranslatedLine> {
        std::iter::once(&self.primary).chain(self.rest.iter())
    }

    /// Never zero — `Translations` is non-empty by construction.
    pub fn count(&self) -> usize {
        1 + self.rest.len()
    }

    pub fn for_language(&self, language: &LanguageCode) -> Option<&TranslatedLine> {
        self.iter().find(|l| l.language() == language)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, bon::Builder)]
pub struct Subtitle {
    translations: Translations,
    original: Option<OriginalText>,
}

impl Subtitle {
    /// The speaker as the primary language renders them. Derived from the
    /// primary line rather than stored twice, so the two can never disagree.
    pub fn speaker(&self) -> Option<&SpeakerName> {
        self.translations.primary().speaker()
    }

    /// The speaker's name in every language that supplied one, primary
    /// first — what the band shows as "Vasily (Василы)".
    pub fn speaker_names(&self) -> Vec<&SpeakerName> {
        let mut names: Vec<&SpeakerName> = Vec::new();
        for line in self.translations.iter() {
            if let Some(name) = line.speaker()
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
        names
    }

    pub fn translations(&self) -> &Translations {
        &self.translations
    }

    /// The primary language's text — what the typewriter reveals.
    pub fn dialogue(&self) -> &DialogueText {
        self.translations.primary().text()
    }

    pub fn original(&self) -> Option<&OriginalText> {
        self.original.as_ref()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn speaker_accepts_trimmed_non_empty() {
        let s = SpeakerName::new("  Claire  ").unwrap();
        assert_eq!(s.as_str(), "Claire");
    }

    #[test]
    fn speaker_rejects_empty() {
        assert_eq!(SpeakerName::new(""), Err(DomainError::EmptySpeakerName));
        assert_eq!(SpeakerName::new("   "), Err(DomainError::EmptySpeakerName));
    }

    #[test]
    fn speaker_rejects_over_64_chars() {
        let long = "x".repeat(65);
        assert_eq!(
            SpeakerName::new(&long),
            Err(DomainError::SpeakerNameTooLong(65))
        );
    }

    #[test]
    fn speaker_accepts_exactly_64_chars() {
        let ok = "x".repeat(64);
        assert!(SpeakerName::new(&ok).is_ok());
    }

    #[test]
    fn speaker_counts_chars_not_bytes() {
        let jp = "クレア少佐".repeat(12);
        assert_eq!(jp.chars().count(), 60);
        assert!(SpeakerName::new(&jp).is_ok());
    }

    #[test]
    fn dialogue_accepts_multiline() {
        let d = DialogueText::new("Line one\nLine two").unwrap();
        assert_eq!(d.as_str(), "Line one\nLine two");
    }

    #[test]
    fn dialogue_rejects_empty() {
        assert_eq!(DialogueText::new(""), Err(DomainError::EmptyDialogueText));
        assert_eq!(
            DialogueText::new("  \n "),
            Err(DomainError::EmptyDialogueText)
        );
    }

    #[test]
    fn original_rejects_empty() {
        assert_eq!(OriginalText::new(""), Err(DomainError::EmptyOriginalText));
    }

    fn line(lang: &str, text: &str) -> TranslatedLine {
        TranslatedLine::new(
            LanguageCode::new(lang).unwrap(),
            DialogueText::new(text).unwrap(),
        )
    }

    #[test]
    fn subtitle_builder_with_all_fields() {
        let sub = Subtitle::builder()
            .translations(
                Translations::single(line("en", "You should be aware."))
                    .with_primary_speaker(Some(SpeakerName::new("Claire").unwrap())),
            )
            .original(OriginalText::new("そのような甘えが").unwrap())
            .build();
        assert_eq!(sub.speaker().unwrap().as_str(), "Claire");
        assert_eq!(sub.dialogue().as_str(), "You should be aware.");
        assert_eq!(sub.original().unwrap().as_str(), "そのような甘えが");
    }

    #[test]
    fn subtitle_builder_without_speaker_or_original() {
        let sub = Subtitle::builder()
            .translations(Translations::single(line("en", "A subtitle line.")))
            .build();
        assert!(sub.speaker().is_none());
        assert!(sub.original().is_none());
    }

    #[test]
    fn translations_reject_an_empty_list() {
        assert_eq!(
            Translations::new(Vec::new()),
            Err(DomainError::EmptyTranslations)
        );
    }

    #[test]
    fn primary_is_the_first_configured_language() {
        let t = Translations::new(vec![line("ru", "Ты должна знать."), line("en", "You know.")])
            .unwrap();
        assert_eq!(t.primary().language().as_str(), "ru");
        assert_eq!(t.count(), 2);
    }

    #[test]
    fn dialogue_is_the_primary_translation() {
        let sub = Subtitle::builder()
            .translations(
                Translations::new(vec![line("ru", "Ты должна знать."), line("en", "You know.")])
                    .unwrap(),
            )
            .build();
        assert_eq!(sub.dialogue().as_str(), "Ты должна знать.");
    }

    #[test]
    fn iter_yields_every_language_in_order() {
        let t = Translations::new(vec![
            line("en", "One."),
            line("ru", "Два."),
            line("pt", "Tres."),
        ])
        .unwrap();
        let langs: Vec<&str> = t.iter().map(|l| l.language().as_str()).collect();
        assert_eq!(langs, vec!["en", "ru", "pt"]);
    }

    #[test]
    fn for_language_finds_a_secondary_line() {
        let t = Translations::new(vec![line("en", "One."), line("ru", "Два.")]).unwrap();
        assert_eq!(t.for_language(&LanguageCode::new("ru").unwrap()).unwrap().text().as_str(), "Два.");
        assert!(t.for_language(&LanguageCode::new("de").unwrap()).is_none());
    }
}
