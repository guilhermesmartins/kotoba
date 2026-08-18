use serde::Deserialize;

use crate::domain::dialogue::DialogueTranslation;
use crate::domain::language::LanguageCode;
use crate::domain::subtitle::{
    DialogueText, OriginalText, SpeakerName, Subtitle, TranslatedLine, Translations,
};

#[derive(Debug, Deserialize)]
pub struct WireTranslation {
    #[serde(default)]
    lang: String,
    #[serde(default)]
    speaker: String,
    #[serde(default)]
    text: String,
}

#[derive(Debug, Deserialize)]
pub struct WireDialogue {
    #[serde(default)]
    is_same_as_prior: bool,
    has_dialogue: bool,
    #[serde(default)]
    detected_source_lang: String,
    #[serde(default)]
    original_text: String,
    #[serde(default)]
    translations: Vec<WireTranslation>,
}

impl WireDialogue {
    /// `requested` is the configured target order. The model is asked to emit
    /// the languages in that order but is not trusted to: the band stacks
    /// lines in the order the user configured, whatever order they arrive in.
    pub fn into_domain(self, requested: &[LanguageCode]) -> DialogueTranslation {
        if self.is_same_as_prior {
            return DialogueTranslation::SameAsLast;
        }
        let detected = LanguageCode::new(&self.detected_source_lang).ok();
        if !self.has_dialogue {
            return DialogueTranslation::NoDialogue {
                detected_source_lang: detected,
            };
        }
        let original = OriginalText::new(&self.original_text).ok();
        // Entries the model mangled — unknown code, blank text — are dropped
        // rather than rendered as empty lines, as is any line that just
        // repeats the text already on screen.
        let parsed: Vec<TranslatedLine> = self
            .translations
            .iter()
            .filter_map(|t| {
                let lang = LanguageCode::new(&t.lang).ok()?;
                let text = DialogueText::new(&t.text).ok()?;
                if original.as_ref().is_some_and(|o| text.echoes(o)) {
                    return None;
                }
                Some(
                    TranslatedLine::new(lang, text)
                        .with_speaker(SpeakerName::new(&t.speaker).ok()),
                )
            })
            .collect();
        let mut lines: Vec<TranslatedLine> = Vec::with_capacity(parsed.len());
        for want in requested {
            if let Some(line) = parsed.iter().find(|l| l.language() == want) {
                lines.push(line.clone());
            }
        }
        // A language we did not ask for still beats losing the line entirely.
        for line in &parsed {
            if !lines.iter().any(|kept| kept.language() == line.language()) {
                lines.push(line.clone());
            }
        }
        let Ok(translations) = Translations::new(lines) else {
            // The model claimed dialogue but produced no usable translation —
            // treat it as a no-dialogue frame rather than a blank subtitle.
            return DialogueTranslation::NoDialogue {
                detected_source_lang: detected,
            };
        };
        let subtitle = Subtitle::builder()
            .translations(translations)
            .maybe_original(original)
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

    fn langs(codes: &[&str]) -> Vec<LanguageCode> {
        codes.iter().map(|c| LanguageCode::new(c).unwrap()).collect()
    }

    fn parse(json: &str) -> DialogueTranslation {
        parse_for(json, &["en"])
    }

    fn parse_for(json: &str, requested: &[&str]) -> DialogueTranslation {
        serde_json::from_str::<WireDialogue>(json)
            .expect("valid wire JSON")
            .into_domain(&langs(requested))
    }

    #[test]
    fn full_dialogue_maps_to_subtitle() {
        let t = parse(
            r#"{"has_dialogue":true,"detected_source_lang":"ja","original_text":"そのような甘えが","translations":[{"lang":"en","speaker":"Claire","text":"You should be aware."}]}"#,
        );
        let subtitle = t.subtitle().expect("dialogue");
        assert_eq!(subtitle.speaker().unwrap().as_str(), "Claire");
        assert_eq!(subtitle.dialogue().as_str(), "You should be aware.");
        assert_eq!(subtitle.original().unwrap().as_str(), "そのような甘えが");
        assert_eq!(t.detected_source_lang().unwrap().as_str(), "ja");
    }

    #[test]
    fn every_requested_language_becomes_a_line_in_order() {
        let t = parse(
            r#"{"has_dialogue":true,"detected_source_lang":"ja","speaker":"Claire","original_text":"知ってるはず","translations":[{"lang":"en","text":"You should know."},{"lang":"ru","text":"Ты должна знать."}]}"#,
        );
        let subtitle = t.subtitle().expect("dialogue");
        let translations = subtitle.translations();
        assert_eq!(translations.count(), 2);
        assert_eq!(translations.primary().language().as_str(), "en");
        assert_eq!(subtitle.dialogue().as_str(), "You should know.");
        let ru = LanguageCode::new("ru").unwrap();
        assert_eq!(
            translations.for_language(&ru).unwrap().text().as_str(),
            "Ты должна знать."
        );
    }

    #[test]
    fn each_language_carries_its_own_speaker_name() {
        let t = parse_for(
            r#"{"has_dialogue":true,"detected_source_lang":"ja","original_text":"ふう、やれやれ……","translations":[{"lang":"en","speaker":"Boy","text":"Phew, good grief..."},{"lang":"ru","speaker":"Мальчик","text":"Фух, ну и дела..."}]}"#,
            &["en", "ru"],
        );
        let subtitle = t.subtitle().expect("dialogue");
        assert_eq!(subtitle.speaker().unwrap().as_str(), "Boy");
        let ru = LanguageCode::new("ru").unwrap();
        assert_eq!(
            subtitle
                .translations()
                .for_language(&ru)
                .unwrap()
                .speaker()
                .unwrap()
                .as_str(),
            "Мальчик"
        );
        let names: Vec<&str> = subtitle.speaker_names().iter().map(|n| n.as_str()).collect();
        assert_eq!(names, vec!["Boy", "Мальчик"]);
    }

    #[test]
    fn a_speaker_name_shared_across_languages_is_listed_once() {
        // A Latin-script name needs no transliteration for en/pt.
        let t = parse_for(
            r#"{"has_dialogue":true,"detected_source_lang":"ja","original_text":"了解","translations":[{"lang":"en","speaker":"Vasily","text":"Understood."},{"lang":"pt","speaker":"Vasily","text":"Entendido."}]}"#,
            &["en", "pt"],
        );
        let subtitle = t.subtitle().expect("dialogue");
        let names: Vec<&str> = subtitle.speaker_names().iter().map(|n| n.as_str()).collect();
        assert_eq!(names, vec!["Vasily"]);
    }

    #[test]
    fn a_blank_speaker_entry_is_no_speaker() {
        let t = parse_for(
            r#"{"has_dialogue":true,"detected_source_lang":"ja","original_text":"了解","translations":[{"lang":"en","speaker":"Vasily","text":"Understood."},{"lang":"ru","speaker":"","text":"Понятно."}]}"#,
            &["en", "ru"],
        );
        let subtitle = t.subtitle().expect("dialogue");
        let ru = LanguageCode::new("ru").unwrap();
        assert!(
            subtitle
                .translations()
                .for_language(&ru)
                .unwrap()
                .speaker()
                .is_none()
        );
        let names: Vec<&str> = subtitle.speaker_names().iter().map(|n| n.as_str()).collect();
        assert_eq!(names, vec!["Vasily"]);
    }

    #[test]
    fn the_configured_order_wins_over_the_models_order() {
        // Asked for ru,en; model answered en,ru. The band leads with ru.
        let t = parse_for(
            r#"{"has_dialogue":true,"detected_source_lang":"ja","speaker":"","original_text":"","translations":[{"lang":"en","text":"You should know."},{"lang":"ru","text":"Ты должна знать."}]}"#,
            &["ru", "en"],
        );
        let subtitle = t.subtitle().expect("dialogue");
        let order: Vec<&str> = subtitle
            .translations()
            .iter()
            .map(|l| l.language().as_str())
            .collect();
        assert_eq!(order, vec!["ru", "en"]);
        assert_eq!(subtitle.dialogue().as_str(), "Ты должна знать.");
    }

    #[test]
    fn an_unrequested_language_is_kept_after_the_requested_ones() {
        let t = parse_for(
            r#"{"has_dialogue":true,"detected_source_lang":"ja","speaker":"","original_text":"","translations":[{"lang":"de","text":"Unbestellt."},{"lang":"en","text":"Asked for."}]}"#,
            &["en"],
        );
        let subtitle = t.subtitle().expect("dialogue");
        let order: Vec<&str> = subtitle
            .translations()
            .iter()
            .map(|l| l.language().as_str())
            .collect();
        assert_eq!(order, vec!["en", "de"]);
    }

    #[test]
    fn a_translation_that_echoes_the_screen_is_not_a_subtitle() {
        // English game, English target: the "translation" is the screen text.
        let t = parse(
            r#"{"has_dialogue":true,"detected_source_lang":"en","speaker":"","original_text":"Press START","translations":[{"lang":"en","text":"Press START"}]}"#,
        );
        assert!(t.subtitle().is_none());
    }

    #[test]
    fn the_echo_check_ignores_case_and_spacing() {
        let t = parse(
            r#"{"has_dialogue":true,"detected_source_lang":"en","speaker":"","original_text":"Press  START","translations":[{"lang":"en","text":"press start"}]}"#,
        );
        assert!(t.subtitle().is_none());
    }

    #[test]
    fn only_the_echoing_language_is_dropped() {
        // en echoes the screen, ru does not — the band still earns its place.
        let t = parse_for(
            r#"{"has_dialogue":true,"detected_source_lang":"en","speaker":"","original_text":"Press START","translations":[{"lang":"en","text":"Press START"},{"lang":"ru","text":"Нажмите СТАРТ"}]}"#,
            &["en", "ru"],
        );
        let subtitle = t.subtitle().expect("dialogue");
        assert_eq!(subtitle.translations().count(), 1);
        assert_eq!(subtitle.dialogue().as_str(), "Нажмите СТАРТ");
    }

    #[test]
    fn a_real_translation_is_never_mistaken_for_an_echo() {
        let t = parse(
            r#"{"has_dialogue":true,"detected_source_lang":"ja","speaker":"","original_text":"知ってるはず","translations":[{"lang":"en","text":"You should know."}]}"#,
        );
        assert_eq!(
            t.subtitle().expect("dialogue").dialogue().as_str(),
            "You should know."
        );
    }

    #[test]
    fn a_mangled_entry_is_dropped_but_the_rest_survive() {
        let t = parse(
            r#"{"has_dialogue":true,"detected_source_lang":"ja","speaker":"","original_text":"","translations":[{"lang":"en","text":"Kept."},{"lang":"???","text":"Bad code."},{"lang":"ru","text":"   "}]}"#,
        );
        let subtitle = t.subtitle().expect("dialogue");
        assert_eq!(subtitle.translations().count(), 1);
        assert_eq!(subtitle.dialogue().as_str(), "Kept.");
    }

    #[test]
    fn empty_speaker_and_original_become_none() {
        let t = parse(
            r#"{"has_dialogue":true,"detected_source_lang":"ja","speaker":"","original_text":"","translations":[{"lang":"en","text":"A line."}]}"#,
        );
        let subtitle = t.subtitle().expect("dialogue");
        assert!(subtitle.speaker().is_none());
        assert!(subtitle.original().is_none());
    }

    #[test]
    fn no_dialogue_maps_to_no_dialogue() {
        let t = parse(
            r#"{"has_dialogue":false,"detected_source_lang":"","speaker":"","original_text":"","translations":[]}"#,
        );
        assert!(t.subtitle().is_none());
        assert!(t.detected_source_lang().is_none());
    }

    #[test]
    fn dialogue_with_no_usable_translation_degrades_to_no_dialogue() {
        let t = parse(
            r#"{"has_dialogue":true,"detected_source_lang":"ja","speaker":"X","original_text":"y","translations":[{"lang":"en","text":"  "}]}"#,
        );
        assert!(t.subtitle().is_none());
    }

    #[test]
    fn dialogue_with_an_empty_translations_array_degrades_to_no_dialogue() {
        let t = parse(
            r#"{"has_dialogue":true,"detected_source_lang":"ja","speaker":"X","original_text":"y","translations":[]}"#,
        );
        assert!(t.subtitle().is_none());
    }

    #[test]
    fn invalid_language_code_is_dropped() {
        let t = parse(
            r#"{"has_dialogue":true,"detected_source_lang":"???","speaker":"","original_text":"","translations":[{"lang":"en","text":"Hi."}]}"#,
        );
        assert!(t.detected_source_lang().is_none());
    }
}
