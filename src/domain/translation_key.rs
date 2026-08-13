use crate::domain::language::LanguageCode;

/// Identifies a translation for reuse: the text the on-device OCR read, plus
/// the languages it was translated into. The languages are part of the key so
/// switching targets never serves a subtitle in the old language.
///
/// The screenshot is deliberately *not* part of the key — the pixels differ
/// every frame (animation, cursor blink) while the dialogue is the same, and
/// keying on them would never hit.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TranslationKey(String);

impl TranslationKey {
    pub fn new(ocr_text: &str, langs: &[LanguageCode]) -> Self {
        let text = ocr_text.split_whitespace().collect::<Vec<_>>().join(" ");
        let langs = langs
            .iter()
            .map(LanguageCode::as_str)
            .collect::<Vec<_>>()
            .join(",");
        // Unit separator: no language code or OCR reading contains one, so
        // the two halves cannot be confused for each other.
        Self(format!("{langs}\u{1f}{text}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn langs(codes: &[&str]) -> Vec<LanguageCode> {
        codes.iter().map(|c| LanguageCode::new(c).unwrap()).collect()
    }

    #[test]
    fn the_same_line_and_languages_give_the_same_key() {
        let a = TranslationKey::new("ふう、やれやれ……", &langs(&["en", "ru"]));
        let b = TranslationKey::new("ふう、やれやれ……", &langs(&["en", "ru"]));
        assert_eq!(a, b);
    }

    #[test]
    fn whitespace_jitter_does_not_miss() {
        let a = TranslationKey::new("Phew,  good   grief", &langs(&["en"]));
        let b = TranslationKey::new(" Phew, good grief ", &langs(&["en"]));
        assert_eq!(a, b);
    }

    #[test]
    fn a_different_language_set_is_a_different_key() {
        let a = TranslationKey::new("同じ台詞", &langs(&["en"]));
        let b = TranslationKey::new("同じ台詞", &langs(&["en", "ru"]));
        assert_ne!(a, b);
    }

    #[test]
    fn language_order_matters_because_the_band_order_does() {
        let a = TranslationKey::new("同じ台詞", &langs(&["en", "ru"]));
        let b = TranslationKey::new("同じ台詞", &langs(&["ru", "en"]));
        assert_ne!(a, b);
    }

    #[test]
    fn text_and_languages_cannot_be_confused_for_each_other() {
        // Without a separator these would collide.
        let a = TranslationKey::new("x", &langs(&["en", "ru"]));
        let b = TranslationKey::new("ru,x", &langs(&["en"]));
        assert_ne!(a, b);
    }
}
