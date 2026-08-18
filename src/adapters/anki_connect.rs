use std::hash::{Hash, Hasher};

use async_trait::async_trait;
use base64::Engine;

use crate::domain::anki::{AnkiCard, DeckName};
use crate::domain::speech::AudioClip;
use crate::ports::card_exporter::{CardExporter, CardOutcome, ExportError};

const DEFAULT_URL: &str = "http://127.0.0.1:8765";
/// Our own note type rather than "Basic": localized Anki installs rename the
/// stock models ("Basic" is "Простой" in Russian), so their names cannot be
/// relied on.
const MODEL_NAME: &str = "Kotoba Basic";

/// Talks to the AnkiConnect add-on of a running Anki. Every call is a POST of
/// `{action, version, params}` to localhost.
pub struct AnkiConnectExporter {
    client: reqwest::Client,
    url: String,
}

impl AnkiConnectExporter {
    pub fn new() -> Result<Self, ExportError> {
        Self::at_url(DEFAULT_URL)
    }

    pub fn at_url(url: &str) -> Result<Self, ExportError> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| ExportError::Unreachable(format!("client build: {e}")))?;
        Ok(Self {
            client,
            url: url.to_owned(),
        })
    }

    async fn invoke(
        &self,
        action: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, ExportError> {
        let body = serde_json::json!({
            "action": action,
            "version": 6,
            "params": params,
        });
        let response = self
            .client
            .post(&self.url)
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                ExportError::Unreachable(format!(
                    "{e} — is Anki running with the AnkiConnect add-on installed?"
                ))
            })?;
        let reply: serde_json::Value = response
            .json()
            .await
            .map_err(|e| ExportError::Api(format!("{action}: {e}")))?;
        if let Some(error) = reply.get("error").and_then(|e| e.as_str()) {
            return Err(ExportError::Api(format!("{action}: {error}")));
        }
        Ok(reply.get("result").cloned().unwrap_or(serde_json::Value::Null))
    }

    async fn ensure_model(&self) -> Result<(), ExportError> {
        let names = self.invoke("modelNames", serde_json::json!({})).await?;
        let exists = names
            .as_array()
            .is_some_and(|list| list.iter().any(|n| n.as_str() == Some(MODEL_NAME)));
        if exists {
            return Ok(());
        }
        self.invoke(
            "createModel",
            serde_json::json!({
                "modelName": MODEL_NAME,
                "inOrderFields": ["Front", "Back"],
                "css": ".card { font-family: sans-serif; font-size: 24px; text-align: center; }",
                "cardTemplates": [{
                    "Name": "Card 1",
                    "Front": "{{Front}}",
                    "Back": "{{FrontSide}}<hr id=answer>{{Back}}",
                }],
            }),
        )
        .await?;
        Ok(())
    }
}

/// Anki fields are HTML — a game line with `<` or a line break must survive
/// the trip onto the card.
fn field_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\n', "<br>")
}

/// Stable per (language, text) so re-exports overwrite the same media file
/// instead of piling up copies in Anki's collection.
fn audio_filename(card: &AnkiCard) -> String {
    let mut hasher = std::hash::DefaultHasher::new();
    card.direction().front().as_str().hash(&mut hasher);
    card.front().as_str().hash(&mut hasher);
    format!("kotoba-{:016x}.mp3", hasher.finish())
}

#[async_trait]
impl CardExporter for AnkiConnectExporter {
    async fn prepare(&self, deck: &DeckName) -> Result<(), ExportError> {
        self.invoke("version", serde_json::json!({})).await?;
        self.invoke("createDeck", serde_json::json!({"deck": deck.as_str()}))
            .await?;
        self.ensure_model().await
    }

    async fn add_card(
        &self,
        deck: &DeckName,
        card: &AnkiCard,
        audio: Option<&AudioClip>,
    ) -> Result<CardOutcome, ExportError> {
        let mut note = serde_json::json!({
            "deckName": deck.as_str(),
            "modelName": MODEL_NAME,
            "fields": {
                "Front": field_html(card.front().as_str()),
                "Back": field_html(card.back().as_str()),
            },
            "tags": ["kotoba"],
            "options": {
                "allowDuplicate": false,
                "duplicateScope": "deck",
            },
        });
        if let Some(clip) = audio {
            note["audio"] = serde_json::json!([{
                "data": base64::engine::general_purpose::STANDARD.encode(clip.bytes()),
                "filename": audio_filename(card),
                "fields": ["Front"],
            }]);
        }
        match self.invoke("addNote", serde_json::json!({"note": note})).await {
            Ok(_) => Ok(CardOutcome::Added),
            Err(ExportError::Api(message)) if message.contains("duplicate") => {
                Ok(CardOutcome::Duplicate)
            }
            Err(e) => Err(e),
        }
    }

    /// Notes were added live; nothing is buffered.
    async fn finish(&self, _deck: &DeckName) -> Result<(), ExportError> {
        Ok(())
    }

    async fn list_decks(&self) -> Result<Vec<DeckName>, ExportError> {
        let names = self.invoke("deckNames", serde_json::json!({})).await?;
        let decks = names
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|n| n.as_str())
                    .filter_map(|n| DeckName::new(n).ok())
                    .collect()
            })
            .unwrap_or_default();
        Ok(decks)
    }

    /// `canAddNotes` checks each note against the collection without adding
    /// it — the note type must already exist for the check to mean anything,
    /// so this ensures it first (idempotent; only creates it if missing).
    async fn count_duplicates(
        &self,
        deck: &DeckName,
        cards: &[AnkiCard],
    ) -> Result<usize, ExportError> {
        if cards.is_empty() {
            return Ok(0);
        }
        self.invoke("version", serde_json::json!({})).await?;
        self.ensure_model().await?;
        let notes: Vec<serde_json::Value> = cards
            .iter()
            .map(|card| {
                serde_json::json!({
                    "deckName": deck.as_str(),
                    "modelName": MODEL_NAME,
                    "fields": {
                        "Front": field_html(card.front().as_str()),
                        "Back": field_html(card.back().as_str()),
                    },
                    "tags": ["kotoba"],
                    "options": {
                        "allowDuplicate": false,
                        "duplicateScope": "deck",
                    },
                })
            })
            .collect();
        let result = self
            .invoke("canAddNotes", serde_json::json!({"notes": notes}))
            .await?;
        let can_add = result
            .as_array()
            .map(|flags| flags.iter().filter(|f| f.as_bool() == Some(true)).count())
            .unwrap_or(cards.len());
        Ok(cards.len().saturating_sub(can_add))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::domain::language::LanguageCode;
    use crate::domain::anki::CardDirection;
    use crate::domain::subtitle::DialogueText;

    fn card(front: &str) -> AnkiCard {
        AnkiCard::new(
            CardDirection::new(LanguageCode::japanese(), LanguageCode::english()).unwrap(),
            DialogueText::new(front).unwrap(),
            DialogueText::new("Hello").unwrap(),
        )
    }

    #[test]
    fn audio_filename_is_stable_per_front() {
        assert_eq!(audio_filename(&card("こんにちは")), audio_filename(&card("こんにちは")));
        assert_ne!(audio_filename(&card("こんにちは")), audio_filename(&card("さようなら")));
    }
}
