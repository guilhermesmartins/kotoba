use crate::domain::error::DomainError;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LanguageCode(String);

impl LanguageCode {
    pub fn new(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DomainError::EmptyLanguageCode);
        }
        let first_is_alpha = trimmed
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic());
        if !first_is_alpha {
            return Err(DomainError::InvalidLanguageCode(trimmed.to_owned()));
        }
        let all_valid = trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !all_valid {
            return Err(DomainError::InvalidLanguageCode(trimmed.to_owned()));
        }
        Ok(Self(trimmed.to_ascii_lowercase()))
    }

    pub fn english() -> Self {
        Self(String::from("en"))
    }

    pub fn japanese() -> Self {
        Self(String::from("ja"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An ordered, non-empty set of target languages, as the user writes it:
/// `"en,ru"`. Non-empty structurally — a head plus a tail — so no code
/// downstream has to handle "translated into nothing".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetLanguages {
    primary: LanguageCode,
    additional: Vec<LanguageCode>,
}

impl TargetLanguages {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let codes = raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(LanguageCode::new)
            .collect::<Result<Vec<_>, DomainError>>()?;
        let mut codes = codes.into_iter();
        let Some(primary) = codes.next() else {
            return Err(DomainError::EmptyTargetLanguages);
        };
        // A language repeated in the list would render the same line twice.
        let mut additional: Vec<LanguageCode> = Vec::new();
        for code in codes {
            if code != primary && !additional.contains(&code) {
                additional.push(code);
            }
        }
        Ok(Self {
            primary,
            additional,
        })
    }

    pub fn primary(&self) -> &LanguageCode {
        &self.primary
    }

    pub fn additional(&self) -> &[LanguageCode] {
        &self.additional
    }

    /// Round-trips through `parse` — this is what the GUI shows in its field.
    pub fn to_display(&self) -> String {
        std::iter::once(self.primary.as_str())
            .chain(self.additional.iter().map(LanguageCode::as_str))
            .collect::<Vec<_>>()
            .join(",")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn accepts_lowercase_two_letter() {
        let code = LanguageCode::new("en").unwrap();
        assert_eq!(code.as_str(), "en");
    }

    #[test]
    fn accepts_bcp47_subtag() {
        let code = LanguageCode::new("pt-BR").unwrap();
        assert_eq!(code.as_str(), "pt-br");
    }

    #[test]
    fn lowercases_input() {
        let code = LanguageCode::new("EN").unwrap();
        assert_eq!(code.as_str(), "en");
    }

    #[test]
    fn trims_whitespace() {
        let code = LanguageCode::new("  en  ").unwrap();
        assert_eq!(code.as_str(), "en");
    }

    #[test]
    fn rejects_empty() {
        assert_eq!(LanguageCode::new(""), Err(DomainError::EmptyLanguageCode));
    }

    #[test]
    fn rejects_whitespace_only() {
        assert_eq!(
            LanguageCode::new("   "),
            Err(DomainError::EmptyLanguageCode)
        );
    }

    #[test]
    fn rejects_leading_digit() {
        assert!(matches!(
            LanguageCode::new("1en"),
            Err(DomainError::InvalidLanguageCode(_))
        ));
    }

    #[test]
    fn rejects_special_chars() {
        assert!(matches!(
            LanguageCode::new("en!"),
            Err(DomainError::InvalidLanguageCode(_))
        ));
    }

    #[test]
    fn english_constant_works() {
        assert_eq!(LanguageCode::english().as_str(), "en");
    }

    #[test]
    fn japanese_constant_works() {
        assert_eq!(LanguageCode::japanese().as_str(), "ja");
    }

    #[test]
    fn a_single_code_parses_to_a_lone_primary() {
        let t = TargetLanguages::parse("en").unwrap();
        assert_eq!(t.primary().as_str(), "en");
        assert!(t.additional().is_empty());
    }

    #[test]
    fn a_comma_list_keeps_its_order() {
        let t = TargetLanguages::parse("ru,en,pt-BR").unwrap();
        assert_eq!(t.primary().as_str(), "ru");
        let extra: Vec<&str> = t.additional().iter().map(LanguageCode::as_str).collect();
        assert_eq!(extra, vec!["en", "pt-br"]);
    }

    #[test]
    fn whitespace_and_blank_entries_are_forgiven() {
        let t = TargetLanguages::parse(" en , , ru ").unwrap();
        assert_eq!(t.primary().as_str(), "en");
        assert_eq!(t.additional().len(), 1);
    }

    #[test]
    fn a_repeated_language_is_not_rendered_twice() {
        let t = TargetLanguages::parse("en,ru,en,ru").unwrap();
        assert_eq!(t.to_display(), "en,ru");
    }

    #[test]
    fn an_empty_list_is_rejected() {
        assert_eq!(
            TargetLanguages::parse("   "),
            Err(DomainError::EmptyTargetLanguages)
        );
        assert_eq!(
            TargetLanguages::parse(",,"),
            Err(DomainError::EmptyTargetLanguages)
        );
    }

    #[test]
    fn an_invalid_code_in_the_list_fails_the_whole_parse() {
        assert!(matches!(
            TargetLanguages::parse("en,???"),
            Err(DomainError::InvalidLanguageCode(_))
        ));
    }

    #[test]
    fn display_round_trips_through_parse() {
        let t = TargetLanguages::parse("ru,en").unwrap();
        assert_eq!(t.to_display(), "ru,en");
        assert_eq!(TargetLanguages::parse(&t.to_display()).unwrap(), t);
    }
}
