use async_trait::async_trait;

use crate::domain::anki::{AnkiCard, DeckName};
use crate::domain::speech::AudioClip;

#[derive(Debug, Clone, thiserror::Error)]
pub enum ExportError {
    #[error("Anki is not reachable: {0}")]
    Unreachable(String),
    #[error("Anki refused the request: {0}")]
    Api(String),
}

/// Whether Anki took the note or already had it. A duplicate is a normal
/// outcome of re-exporting a session, not a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardOutcome {
    Added,
    Duplicate,
}

#[async_trait]
pub trait CardExporter: Send + Sync {
    /// One-time setup for an export run: reachability, deck and note type.
    async fn prepare(&self, deck: &DeckName) -> Result<(), ExportError>;

    async fn add_card(
        &self,
        deck: &DeckName,
        card: &AnkiCard,
        audio: Option<&AudioClip>,
    ) -> Result<CardOutcome, ExportError>;

    /// The batch is complete. Live destinations already added every note;
    /// file destinations write the deck package here.
    async fn finish(&self, deck: &DeckName) -> Result<(), ExportError>;

    /// The decks this destination already knows, for the review UI's picker.
    /// Destinations that cannot enumerate decks (a file yet to exist) list
    /// none.
    async fn list_decks(&self) -> Result<Vec<DeckName>, ExportError> {
        Ok(Vec::new())
    }

    /// How many of `cards` already exist in `deck`, checked without adding
    /// anything — a pre-flight count for the review UI. Destinations with no
    /// live collection to check against (a file yet to be written) report
    /// zero rather than guessing.
    async fn count_duplicates(
        &self,
        _deck: &DeckName,
        _cards: &[AnkiCard],
    ) -> Result<usize, ExportError> {
        Ok(0)
    }
}
