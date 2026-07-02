use serde::Deserialize;

use crate::domain::dialogue::DialogueTranslation;
use crate::domain::language::LanguageCode;
use crate::domain::subtitle::{DialogueText, OriginalText, SpeakerName, Subtitle};

#[derive(Debug, Deserialize)]
pub struct WireDialogue {
    has_dialogue: bool,
    #[serde(default)]
    detected_source_lang: String,
    #[serde(default)]
    speaker: String,
    #[serde(default)]
    original_text: String,
    #[serde(default)]
    translation: String,
}

impl WireDialogue {
    pub fn into_domain(self) -> DialogueTranslation {
        let detected = LanguageCode::new(&self.detected_source_lang).ok();
        if !self.has_dialogue {
            return DialogueTranslation::NoDialogue {
                detected_source_lang: detected,
            };
        }
        let Ok(dialogue) = DialogueText::new(&self.translation) else {
            // The model claimed dialogue but produced no translation text —
            // treat it as a no-dialogue frame rather than a blank subtitle.
            return DialogueTranslation::NoDialogue {
                detected_source_lang: detected,
            };
        };
        let subtitle = Subtitle::builder()
            .maybe_speaker(SpeakerName::new(&self.speaker).ok())
            .dialogue(dialogue)
            .maybe_original(OriginalText::new(&self.original_text).ok())
            .build();
        DialogueTranslation::Dialogue {
            detected_source_lang: detected,
            subtitle,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn parse(json: &str) -> DialogueTranslation {
        serde_json::from_str::<WireDialogue>(json)
            .expect("valid wire JSON")
            .into_domain()
    }

    #[test]
    fn full_dialogue_maps_to_subtitle() {
        let t = parse(
            r#"{"has_dialogue":true,"detected_source_lang":"ja","speaker":"Claire","original_text":"そのような甘えが","translation":"You should be aware."}"#,
        );
        let subtitle = t.subtitle().expect("dialogue");
        assert_eq!(subtitle.speaker().unwrap().as_str(), "Claire");
        assert_eq!(subtitle.dialogue().as_str(), "You should be aware.");
        assert_eq!(subtitle.original().unwrap().as_str(), "そのような甘えが");
        assert_eq!(t.detected_source_lang().unwrap().as_str(), "ja");
    }

    #[test]
    fn empty_speaker_and_original_become_none() {
        let t = parse(
            r#"{"has_dialogue":true,"detected_source_lang":"ja","speaker":"","original_text":"","translation":"A line."}"#,
        );
        let subtitle = t.subtitle().expect("dialogue");
        assert!(subtitle.speaker().is_none());
        assert!(subtitle.original().is_none());
    }

    #[test]
    fn no_dialogue_maps_to_no_dialogue() {
        let t = parse(
            r#"{"has_dialogue":false,"detected_source_lang":"","speaker":"","original_text":"","translation":""}"#,
        );
        assert!(t.subtitle().is_none());
        assert!(t.detected_source_lang().is_none());
    }

    #[test]
    fn dialogue_with_blank_translation_degrades_to_no_dialogue() {
        let t = parse(
            r#"{"has_dialogue":true,"detected_source_lang":"ja","speaker":"X","original_text":"y","translation":"  "}"#,
        );
        assert!(t.subtitle().is_none());
    }

    #[test]
    fn invalid_language_code_is_dropped() {
        let t = parse(
            r#"{"has_dialogue":true,"detected_source_lang":"???","speaker":"","original_text":"","translation":"Hi."}"#,
        );
        assert!(t.detected_source_lang().is_none());
    }
}
