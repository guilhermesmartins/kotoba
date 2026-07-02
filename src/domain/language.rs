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
}
