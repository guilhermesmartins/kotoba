use serde_json::{Value, json};

use crate::domain::game_context::GameContext;
use crate::domain::glossary::Glossary;

pub fn dialogue_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "has_dialogue": {
                "type": "boolean",
                "description": "True if a main dialogue line or subtitle is visible on screen."
            },
            "detected_source_lang": {
                "type": "string",
                "description": "Lowercase BCP-47 code of the dialogue language (e.g. \"ja\"). Empty string if no dialogue."
            },
            "speaker": {
                "type": "string",
                "description": "Name of the character speaking the line, if visibly attributed, rendered in the target language. Empty string if none."
            },
            "original_text": {
                "type": "string",
                "description": "The dialogue text exactly as written on screen. Empty string if no dialogue."
            },
            "translation": {
                "type": "string",
                "description": "The dialogue translated into the target language. Empty string if no dialogue."
            }
        },
        "required": ["has_dialogue", "detected_source_lang", "speaker", "original_text", "translation"]
    })
}

pub fn system_prompt(target: &str) -> String {
    format!(
        "You are a live subtitle translator for games, anime, and movies. \
Look at the frame and find the MAIN dialogue or subtitle text — the line a \
character is currently speaking, the text in a visual-novel dialogue box, or \
a subtitle strip at the bottom of the picture. \
IGNORE HUD elements, menus, button prompts, item lists, health bars, \
timestamps, stream-chat overlays, watermarks, and decorative text. \
If a speaker name is visibly attributed to the line (a name tag on the \
dialogue box), report it in `speaker` rendered in {target} (translate or \
romanize it); otherwise set `speaker` to an empty string. \
Report the dialogue exactly as written in `original_text`, preserving line \
breaks inside it as the literal two-character sequence `\\n`. \
Translate the dialogue into {target} in `translation`, natural and concise \
like professional subtitles, preserving the same line-break convention. \
Report the language of the dialogue in `detected_source_lang` as a lowercase \
BCP-47 code such as \"ja\". \
If no dialogue or subtitle text is visible, set `has_dialogue` to false and \
every string field to an empty string."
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
        let p = system_prompt("en");
        assert!(p.contains("into en"));
    }

    #[test]
    fn prompt_ignores_hud_and_menus() {
        let p = system_prompt("en");
        assert!(p.contains("IGNORE HUD"));
        assert!(p.contains("menus"));
    }

    #[test]
    fn prompt_requests_speaker_attribution() {
        let p = system_prompt("en");
        assert!(p.contains("`speaker`"));
        assert!(p.contains("name tag"));
    }

    #[test]
    fn prompt_preserves_line_breaks() {
        let p = system_prompt("en");
        assert!(p.contains("\\n"));
    }

    #[test]
    fn prompt_defines_the_no_dialogue_case() {
        let p = system_prompt("en");
        assert!(p.contains("`has_dialogue` to false"));
    }

    #[test]
    fn schema_requires_all_fields() {
        let s = dialogue_schema();
        let required = s["required"].as_array().unwrap();
        for field in [
            "has_dialogue",
            "detected_source_lang",
            "speaker",
            "original_text",
            "translation",
        ] {
            assert!(required.iter().any(|v| v == field), "missing {field}");
        }
        assert_eq!(s["additionalProperties"], serde_json::Value::Bool(false));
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
