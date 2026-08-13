use std::collections::HashSet;
use std::sync::Mutex;

use async_trait::async_trait;
use kotoba::domain::anki::{AnkiCard, DeckName};
use kotoba::domain::speech::AudioClip;
use kotoba::ports::card_exporter::{CardExporter, CardOutcome, ExportError};

#[derive(Debug, Clone)]
pub struct ExportedNote {
    pub deck: String,
    pub front_language: String,
    pub front: String,
    pub back: String,
    pub audio: Option<Vec<u8>>,
}

#[derive(Debug, Default)]
pub struct FakeCardExporter {
    notes: Mutex<Vec<ExportedNote>>,
    prepared_decks: Mutex<Vec<String>>,
    existing_fronts: Mutex<HashSet<String>>,
    finished_decks: Mutex<Vec<String>>,
}

impl FakeCardExporter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn notes(&self) -> Vec<ExportedNote> {
        self.notes
            .lock()
            .expect("fake exporter mutex poisoned")
            .clone()
    }

    pub fn pretend_note_exists(&self, front: &str) {
        self.existing_fronts
            .lock()
            .expect("fake exporter mutex poisoned")
            .insert(front.to_owned());
    }

    pub fn finished_decks(&self) -> Vec<String> {
        self.finished_decks
            .lock()
            .expect("fake exporter mutex poisoned")
            .clone()
    }
}

#[async_trait]
impl CardExporter for FakeCardExporter {
    async fn prepare(&self, deck: &DeckName) -> Result<(), ExportError> {
        self.prepared_decks
            .lock()
            .expect("fake exporter mutex poisoned")
            .push(deck.as_str().to_owned());
        Ok(())
    }

    async fn add_card(
        &self,
        deck: &DeckName,
        card: &AnkiCard,
        audio: Option<&AudioClip>,
    ) -> Result<CardOutcome, ExportError> {
        let already_there = self
            .existing_fronts
            .lock()
            .expect("fake exporter mutex poisoned")
            .contains(card.front().as_str());
        if already_there {
            return Ok(CardOutcome::Duplicate);
        }
        self.notes
            .lock()
            .expect("fake exporter mutex poisoned")
            .push(ExportedNote {
                deck: deck.as_str().to_owned(),
                front_language: card.direction().front().as_str().to_owned(),
                front: card.front().as_str().to_owned(),
                back: card.back().as_str().to_owned(),
                audio: audio.map(|a| a.bytes().to_vec()),
            });
        Ok(CardOutcome::Added)
    }

    async fn finish(&self, deck: &DeckName) -> Result<(), ExportError> {
        self.finished_decks
            .lock()
            .expect("fake exporter mutex poisoned")
            .push(deck.as_str().to_owned());
        Ok(())
    }
}
