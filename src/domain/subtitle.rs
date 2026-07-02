use crate::domain::error::DomainError;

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

#[derive(Debug, Clone, PartialEq, Eq, bon::Builder)]
pub struct Subtitle {
    speaker: Option<SpeakerName>,
    dialogue: DialogueText,
    original: Option<OriginalText>,
}

impl Subtitle {
    pub fn speaker(&self) -> Option<&SpeakerName> {
        self.speaker.as_ref()
    }

    pub fn dialogue(&self) -> &DialogueText {
        &self.dialogue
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

    #[test]
    fn subtitle_builder_with_all_fields() {
        let sub = Subtitle::builder()
            .speaker(SpeakerName::new("Claire").unwrap())
            .dialogue(DialogueText::new("You should be aware.").unwrap())
            .original(OriginalText::new("そのような甘えが").unwrap())
            .build();
        assert_eq!(sub.speaker().unwrap().as_str(), "Claire");
        assert_eq!(sub.dialogue().as_str(), "You should be aware.");
        assert_eq!(sub.original().unwrap().as_str(), "そのような甘えが");
    }

    #[test]
    fn subtitle_builder_without_speaker_or_original() {
        let sub = Subtitle::builder()
            .dialogue(DialogueText::new("A subtitle line.").unwrap())
            .build();
        assert!(sub.speaker().is_none());
        assert!(sub.original().is_none());
    }
}
