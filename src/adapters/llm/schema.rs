use serde_json::{Value, json};

use crate::domain::game_context::GameContext;
use crate::domain::glossary::Glossary;
use crate::domain::subtitle::Subtitle;

pub fn dialogue_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "is_same_as_prior": {
                "type": "boolean",
                "description": "True if the frame's main dialogue is the SAME line as the prior line given in the instructions. Always false when no prior line was given."
            },
            "has_dialogue": {
                "type": "boolean",
                "description": "True if a main dialogue line or subtitle is visible on screen."
            },
            "detected_source_lang": {
                "type": "string",
                "description": "Lowercase BCP-47 code of the dialogue language (e.g. \"ja\"). Empty string if no dialogue."
            },
            "original_text": {
                "type": "string",
                "description": "The dialogue text exactly as written on screen. Empty string if no dialogue."
            },
            "translations": {
                "type": "array",
                "description": "One entry per requested target language, in the order they were requested. Empty array if no dialogue.",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {
                        "lang": {
                            "type": "string",
                            "description": "The BCP-47 code of this entry's language, exactly as requested."
                        },
                        "speaker": {
                            "type": "string",
                            "description": "The speaking character's name written in THIS entry's language — translated or transliterated, never left in the source script. Empty string if the line is not attributed to anyone."
                        },
                        "text": {
                            "type": "string",
                            "description": "The dialogue translated into that language."
                        }
                    },
                    "required": ["lang", "speaker", "text"]
                }
            }
        },
        "required": ["is_same_as_prior", "has_dialogue", "detected_source_lang", "original_text", "translations"]
    })
}

pub fn system_prompt(targets: &[&str]) -> String {
    let list = targets.join(", ");
    format!(
        "You are a live subtitle translator for games, anime, and movies. \
Look at the frame and find the MAIN dialogue or subtitle text — the line a \
character is currently speaking, the text in a visual-novel dialogue box, or \
a subtitle strip at the bottom of the picture. \
IGNORE HUD elements, menus, button prompts, item lists, health bars, \
timestamps, stream-chat overlays, watermarks, and decorative text. \
If a speaker name is visibly attributed to the line (a name tag on the \
dialogue box), report it in EVERY translations entry's `speaker`, each \
written in that entry's own language — translate or transliterate it, and \
never leave it in the source script. A generic tag like \"少年\" becomes \
\"Boy\" in en and \"Мальчик\" in ru. If the line is not attributed to anyone, \
set every `speaker` to an empty string. \
Report the dialogue exactly as written in `original_text`, preserving line \
breaks inside it as the literal two-character sequence `\\n`. \
Translate the dialogue into EACH of these languages: {list}. Emit one \
`translations` entry per language, in exactly that order, with `lang` set to \
the code as given here. Each translation must be natural and concise like \
professional subtitles, preserving the same line-break convention. \
Report the language of the dialogue in `detected_source_lang` as a lowercase \
BCP-47 code such as \"ja\". \
If no dialogue or subtitle text is visible, set `has_dialogue` to false, \
`translations` to an empty array, and every string field to an empty string. \
If the instructions include a PRIOR LINE and the frame's main dialogue is \
that same line — same text, possibly mid-animation or partially revealed — \
set `is_same_as_prior` to true, `has_dialogue` to false, and leave every \
other field empty; do not translate it again. If it is a different line, or \
no prior line was given, set `is_same_as_prior` to false."
    )
}

/// The line the band is currently showing, riding along with the frame so
/// the model itself decides "same line, skip" — OCR-based comparisons kept
/// suppressing genuinely new lines.
pub fn prior_line_preamble(prior: &Subtitle) -> String {
    let original = prior
        .original()
        .map(|o| format!(" Original text: {:?}.", o.as_str()))
        .unwrap_or_default();
    format!(
        "PRIOR LINE: the subtitle overlay is currently showing this line — \
translated: {:?}.{original}\n\n",
        prior.dialogue().as_str()
    )
}

pub fn game_preamble(game: &GameContext) -> String {
    let name = match (game.title(), game.process()) {
        (Some(title), Some(process)) => {
            format!("\"{}\" (process: {})", title.as_str(), process.as_str())
        }
        (Some(title), None) => format!("\"{}\"", title.as_str()),
        (None, Some(process)) => format!("process \"{}\"", process.as_str()),
        (None, None) => return String::new(),
    };
    format!(
        "You are translating the game/app {name}. Use its established \
terminology, character names, and tone.\n\n"
    )
}

pub fn glossary_preamble(glossary: &Glossary, target: &str) -> String {
    if glossary.is_empty() {
        return String::new();
    }
    let mut s = format!(
        "You are translating to {target}. The user has a personal glossary; \
ALWAYS apply these mappings exactly when the source term appears:\n\n\
| Source | Target | Notes |\n|--------|--------|-------|\n"
    );
    for entry in glossary.entries() {
        let notes = entry.notes().unwrap_or("");
        s.push_str(&format!(
            "| {} | {} | {} |\n",
            entry.source(),
            entry.target(),
            notes
        ));
    }
    s.push_str(
        "\nApply glossary first, then translate the rest. If a glossary source \
term appears as a substring, preserve case where reasonable.\n\n",
    );
    s
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::domain::game_context::{ProcessName, WindowTitle};
    use crate::domain::glossary::GlossaryEntry;

    #[test]
    fn prompt_targets_the_requested_language() {
        let p = system_prompt(&["en"]);
        assert!(p.contains("languages: en"));
    }

    #[test]
    fn prompt_lists_several_languages_in_order() {
        let p = system_prompt(&["ru", "en", "pt"]);
        assert!(p.contains("languages: ru, en, pt"));
    }

    #[test]
    fn prompt_ignores_hud_and_menus() {
        let p = system_prompt(&["en"]);
        assert!(p.contains("IGNORE HUD"));
        assert!(p.contains("menus"));
    }

    #[test]
    fn prompt_requests_speaker_attribution() {
        let p = system_prompt(&["en"]);
        assert!(p.contains("`speaker`"));
        assert!(p.contains("name tag"));
        // The name must not survive in the source script.
        assert!(p.contains("never leave it in the source script"));
        assert!(p.contains("entry's own language"));
    }

    #[test]
    fn prompt_preserves_line_breaks() {
        let p = system_prompt(&["en"]);
        assert!(p.contains("\\n"));
    }

    #[test]
    fn prompt_defines_the_no_dialogue_case() {
        let p = system_prompt(&["en"]);
        assert!(p.contains("`has_dialogue` to false"));
    }

    #[test]
    fn schema_requires_all_fields() {
        let s = dialogue_schema();
        let required = s["required"].as_array().unwrap();
        for field in [
            "has_dialogue",
            "detected_source_lang",
            "original_text",
            "translations",
        ] {
            assert!(required.iter().any(|v| v == field), "missing {field}");
        }
        assert_eq!(s["additionalProperties"], serde_json::Value::Bool(false));
    }

    #[test]
    fn translations_is_a_strict_array_of_lang_and_text() {
        let s = dialogue_schema();
        let items = &s["properties"]["translations"]["items"];
        assert_eq!(s["properties"]["translations"]["type"], "array");
        assert_eq!(items["additionalProperties"], serde_json::Value::Bool(false));
        let required = items["required"].as_array().unwrap();
        assert!(required.iter().any(|v| v == "lang"));
        assert!(required.iter().any(|v| v == "speaker"));
        assert!(required.iter().any(|v| v == "text"));
    }

    #[test]
    fn game_preamble_names_title_and_process() {
        let game = GameContext::new(
            Some(ProcessName::new("ed85.exe").unwrap()),
            Some(WindowTitle::new("Trails into Reverie").unwrap()),
        )
        .unwrap();
        let p = game_preamble(&game);
        assert!(p.contains("Trails into Reverie"));
        assert!(p.contains("ed85.exe"));
    }

    #[test]
    fn game_preamble_works_with_title_only() {
        let game = GameContext::new(None, Some(WindowTitle::new("Frieren").unwrap())).unwrap();
        let p = game_preamble(&game);
        assert!(p.contains("Frieren"));
        assert!(!p.contains("process"));
    }

    #[test]
    fn glossary_preamble_contains_mappings() {
        let g = Glossary::new(vec![
            GlossaryEntry::new("ナルト", "Naruto", Some("main character")).unwrap(),
        ]);
        let p = glossary_preamble(&g, "en");
        assert!(p.contains("ナルト"));
        assert!(p.contains("Naruto"));
        assert!(p.contains("main character"));
        assert!(p.contains("personal glossary"));
    }

    #[test]
    fn glossary_preamble_empty_for_empty_glossary() {
        assert_eq!(glossary_preamble(&Glossary::default(), "en"), "");
    }
}
