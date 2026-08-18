use crate::domain::language::LanguageCode;
use crate::domain::subtitle::Subtitle;

#[derive(Debug, Clone, PartialEq)]
pub enum DialogueTranslation {
    NoDialogue {
        detected_source_lang: Option<LanguageCode>,
    },
    /// The frame still shows the line the model was told is already on the
    /// band — nothing to reveal, nothing to record.
    SameAsLast,
    Dialogue {
        detected_source_lang: Option<LanguageCode>,
        subtitle: Subtitle,
    },
}

impl DialogueTranslation {
    pub fn detected_source_lang(&self) -> Option<&LanguageCode> {
        match self {
            Self::NoDialogue {
                detected_source_lang,
            } => detected_source_lang.as_ref(),
            Self::SameAsLast => None,
            Self::Dialogue {
                detected_source_lang,
                subtitle: _,
            } => detected_source_lang.as_ref(),
        }
    }

    pub fn subtitle(&self) -> Option<&Subtitle> {
        match self {
            Self::NoDialogue {
                detected_source_lang: _,
            }
            | Self::SameAsLast => None,
            Self::Dialogue {
                detected_source_lang: _,
                subtitle,
            } => Some(subtitle),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::domain::subtitle::{DialogueText, TranslatedLine, Translations};

    #[test]
    fn no_dialogue_has_no_subtitle() {
        let t = DialogueTranslation::NoDialogue {
            detected_source_lang: Some(LanguageCode::japanese()),
        };
        assert!(t.subtitle().is_none());
        assert_eq!(t.detected_source_lang().unwrap().as_str(), "ja");
    }

    #[test]
    fn dialogue_exposes_subtitle() {
        let sub = Subtitle::builder()
            .translations(Translations::single(TranslatedLine::new(
                LanguageCode::english(),
                DialogueText::new("Hello").unwrap(),
            )))
            .build();
        let t = DialogueTranslation::Dialogue {
            detected_source_lang: None,
            subtitle: sub.clone(),
        };
        assert_eq!(t.subtitle(), Some(&sub));
        assert!(t.detected_source_lang().is_none());
    }
}
