use std::collections::HashMap;
use std::sync::Arc;

use crate::domain::anki::{AnkiCard, DeckName};
use crate::domain::speech::AudioClip;
use crate::ports::card_exporter::{CardExporter, CardOutcome, ExportError};
use crate::ports::speech_synthesizer::{SpeechError, SpeechSynthesizer};

/// Whether exported cards carry generated speech for their front text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardAudio {
    FrontVoice,
    Silent,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExportReport {
    pub added: usize,
    pub duplicates: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum ExportAnkiError {
    #[error("Anki export: {0}")]
    Export(#[from] ExportError),
    #[error("speech synthesis: {0}")]
    Speech(#[from] SpeechError),
}

pub struct ExportAnki {
    synthesizer: Arc<dyn SpeechSynthesizer>,
    exporter: Arc<dyn CardExporter>,
}

impl ExportAnki {
    pub fn new(synthesizer: Arc<dyn SpeechSynthesizer>, exporter: Arc<dyn CardExporter>) -> Self {
        Self {
            synthesizer,
            exporter,
        }
    }

    /// Failing to prepare or to synthesize aborts the run — every remaining
    /// card would fail the same way. A single note Anki refuses only counts
    /// against the report; the rest of the batch still lands.
    pub async fn run(
        &self,
        cards: &[AnkiCard],
        deck: &DeckName,
        audio: CardAudio,
    ) -> Result<ExportReport, ExportAnkiError> {
        self.exporter.prepare(deck).await?;

        // The same front voiced once, however many directions share it.
        let mut voices: HashMap<(String, String), AudioClip> = HashMap::new();
        let mut report = ExportReport::default();
        for card in cards {
            let clip = match audio {
                CardAudio::Silent => None,
                CardAudio::FrontVoice => {
                    let key = (
                        card.direction().front().as_str().to_owned(),
                        card.front().as_str().to_owned(),
                    );
                    match voices.get(&key) {
                        Some(clip) => Some(clip.clone()),
                        None => {
                            let clip = self
                                .synthesizer
                                .synthesize(card.front(), card.direction().front())
                                .await?;
                            voices.insert(key, clip.clone());
                            Some(clip)
                        }
                    }
                }
            };
            match self.exporter.add_card(deck, card, clip.as_ref()).await {
                Ok(CardOutcome::Added) => report.added += 1,
                Ok(CardOutcome::Duplicate) => report.duplicates += 1,
                Err(e) => {
                    tracing::warn!(
                        target: "kotoba::anki",
                        error = %e,
                        front = card.front().as_str(),
                        "note refused; continuing with the rest"
                    );
                    report.failed += 1;
                }
            }
        }
        self.exporter.finish(deck).await?;
        Ok(report)
    }
}
