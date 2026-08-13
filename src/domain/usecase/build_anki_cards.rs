use crate::domain::anki::{AnkiCard, CardDirection};
use crate::domain::transcript::TranscriptEntry;

/// One card per line per direction. A line repeated across the session is
/// used once; a line that never saw a direction's language yields no card for
/// it; a card whose two sides read the same (the model echoed the original)
/// teaches nothing and is dropped.
pub fn build_anki_cards(
    entries: &[TranscriptEntry],
    directions: &[CardDirection],
) -> Vec<AnkiCard> {
    let mut seen_lines: Vec<&str> = Vec::new();
    let mut cards = Vec::new();
    for entry in entries {
        if seen_lines.contains(&entry.identity()) {
            continue;
        }
        seen_lines.push(entry.identity());
        for direction in directions {
            let Some(front) = entry.text_in(direction.front()) else {
                continue;
            };
            let Some(back) = entry.text_in(direction.back()) else {
                continue;
            };
            if front == back {
                continue;
            }
            cards.push(AnkiCard::new(direction.clone(), front, back));
        }
    }
    cards
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::domain::language::LanguageCode;
    use crate::domain::subtitle::{
        DialogueText, OriginalText, Subtitle, TranslatedLine, Translations,
    };

    fn entry(original: &str, en: &str) -> TranscriptEntry {
        let subtitle = Subtitle::builder()
            .translations(Translations::single(TranslatedLine::new(
                LanguageCode::english(),
                DialogueText::new(en).unwrap(),
            )))
            .original(OriginalText::new(original).unwrap())
            .build();
        TranscriptEntry::new(LanguageCode::japanese(), subtitle)
    }

    fn ja_to_en() -> CardDirection {
        CardDirection::new(LanguageCode::japanese(), LanguageCode::english()).unwrap()
    }

    #[test]
    fn an_echoed_translation_makes_no_card() {
        let cards = build_anki_cards(&[entry("Press START", "Press START")], &[ja_to_en()]);
        assert!(cards.is_empty());
    }

    #[test]
    fn no_directions_make_no_cards() {
        let cards = build_anki_cards(&[entry("こんにちは", "Hello")], &[]);
        assert!(cards.is_empty());
    }

    #[test]
    fn a_repeat_far_apart_still_collapses() {
        let entries = [
            entry("こんにちは", "Hello"),
            entry("さようなら", "Goodbye"),
            entry("こんにちは", "Hello"),
        ];
        let cards = build_anki_cards(&entries, &[ja_to_en()]);
        assert_eq!(cards.len(), 2);
    }
}
