use crate::domain::error::DomainError;
use crate::domain::language::LanguageCode;
use crate::domain::subtitle::DialogueText;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeckName(String);

impl DeckName {
    pub fn new(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DomainError::EmptyDeckName);
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One study direction: which language fronts the card and which answers it.
/// Two different languages by construction — a card that asks and answers in
/// the same language teaches nothing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CardDirection {
    front: LanguageCode,
    back: LanguageCode,
}

impl CardDirection {
    pub fn new(front: LanguageCode, back: LanguageCode) -> Result<Self, DomainError> {
        if front == back {
            return Err(DomainError::SameLanguageCardDirection(
                front.as_str().to_owned(),
            ));
        }
        Ok(Self { front, back })
    }

    pub fn front(&self) -> &LanguageCode {
        &self.front
    }

    pub fn back(&self) -> &LanguageCode {
        &self.back
    }
}

/// A ready-to-export note: the same line in two languages, oriented.
#[derive(Debug, Clone, PartialEq)]
pub struct AnkiCard {
    direction: CardDirection,
    front: DialogueText,
    back: DialogueText,
}

impl AnkiCard {
    pub fn new(direction: CardDirection, front: DialogueText, back: DialogueText) -> Self {
        Self {
            direction,
            front,
            back,
        }
    }

    pub fn direction(&self) -> &CardDirection {
        &self.direction
    }

    pub fn front(&self) -> &DialogueText {
        &self.front
    }

    pub fn back(&self) -> &DialogueText {
        &self.back
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn deck_name_accepts_trimmed_non_empty() {
        assert_eq!(DeckName::new("  kotoba  ").unwrap().as_str(), "kotoba");
    }

    #[test]
    fn deck_name_rejects_empty() {
        assert_eq!(DeckName::new("   "), Err(DomainError::EmptyDeckName));
    }

    #[test]
    fn a_direction_needs_two_languages() {
        let d = CardDirection::new(LanguageCode::japanese(), LanguageCode::english()).unwrap();
        assert_eq!(d.front().as_str(), "ja");
        assert_eq!(d.back().as_str(), "en");
    }

    #[test]
    fn a_direction_rejects_the_same_language_twice() {
        assert_eq!(
            CardDirection::new(LanguageCode::english(), LanguageCode::english()),
            Err(DomainError::SameLanguageCardDirection("en".to_owned()))
        );
    }
}
