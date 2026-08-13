use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Mutex;

use async_trait::async_trait;
use genanki_rs::{Deck, Field, Model, Note, Package, Template};

use crate::domain::anki::{AnkiCard, DeckName};
use crate::domain::speech::AudioClip;
use crate::ports::card_exporter::{CardExporter, CardOutcome, ExportError};

/// Fixed and arbitrary — Anki matches note types across imports by this id,
/// so re-importing a kotoba package updates notes instead of forking a new
/// model each time.
const MODEL_ID: i64 = 1_699_070_213_701;
const MODEL_NAME: &str = "Kotoba Basic";

/// Writes the batch as a standalone `.apkg` deck package instead of talking
/// to a running Anki. Cards buffer in memory; `finish` writes the file, so an
/// export that dies midway leaves no half-package behind.
pub struct ApkgFileExporter {
    path: PathBuf,
    pending: Mutex<Vec<PendingNote>>,
}

#[derive(Debug)]
struct PendingNote {
    front: String,
    back: String,
    /// Media name inside the package and the MP3 bytes for it.
    audio: Option<(String, Vec<u8>)>,
}

impl ApkgFileExporter {
    pub fn at_path(path: PathBuf) -> Self {
        Self {
            path,
            pending: Mutex::new(Vec::new()),
        }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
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

fn stable_hash(parts: &[&str]) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    for part in parts {
        part.hash(&mut hasher);
    }
    hasher.finish()
}

fn audio_media_name(card: &AnkiCard) -> String {
    format!(
        "kotoba-{:016x}.mp3",
        stable_hash(&[card.direction().front().as_str(), card.front().as_str()])
    )
}

fn kotoba_model() -> Model {
    Model::new(
        MODEL_ID,
        MODEL_NAME,
        vec![Field::new("Front"), Field::new("Back")],
        vec![
            Template::new("Card 1")
                .qfmt("{{Front}}")
                .afmt("{{FrontSide}}<hr id=answer>{{Back}}"),
        ],
    )
    .css(".card { font-family: sans-serif; font-size: 24px; text-align: center; }")
}

#[async_trait]
impl CardExporter for ApkgFileExporter {
    async fn prepare(&self, _deck: &DeckName) -> Result<(), ExportError> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| ExportError::Api(format!("mkdir {}: {e}", parent.display())))?;
        }
        self.pending
            .lock()
            .map_err(|_| ExportError::Api("pending notes poisoned".to_owned()))?
            .clear();
        Ok(())
    }

    async fn add_card(
        &self,
        _deck: &DeckName,
        card: &AnkiCard,
        audio: Option<&AudioClip>,
    ) -> Result<CardOutcome, ExportError> {
        let note = PendingNote {
            front: field_html(card.front().as_str()),
            back: field_html(card.back().as_str()),
            audio: audio.map(|clip| (audio_media_name(card), clip.bytes().to_vec())),
        };
        self.pending
            .lock()
            .map_err(|_| ExportError::Api("pending notes poisoned".to_owned()))?
            .push(note);
        Ok(CardOutcome::Added)
    }

    async fn finish(&self, deck: &DeckName) -> Result<(), ExportError> {
        let pending = std::mem::take(
            &mut *self
                .pending
                .lock()
                .map_err(|_| ExportError::Api("pending notes poisoned".to_owned()))?,
        );

        let model = kotoba_model();
        // Positive and derived from the name, so re-exports of the same deck
        // merge on import instead of stacking new decks.
        let deck_id = (stable_hash(&[deck.as_str()]) & 0x3fff_ffff_ffff_ffff) as i64;
        let mut package_deck = Deck::new(deck_id, deck.as_str(), "Exported by kotoba");

        let media_dir =
            std::env::temp_dir().join(format!("kotoba-apkg-{}", std::process::id()));
        std::fs::create_dir_all(&media_dir)
            .map_err(|e| ExportError::Api(format!("media dir: {e}")))?;
        let mut media_paths: Vec<String> = Vec::new();

        for note in &pending {
            let front = match &note.audio {
                None => note.front.clone(),
                Some((name, bytes)) => {
                    let file_path = media_dir.join(name);
                    std::fs::write(&file_path, bytes)
                        .map_err(|e| ExportError::Api(format!("media write: {e}")))?;
                    let file_path = file_path
                        .to_str()
                        .ok_or_else(|| ExportError::Api("non-UTF-8 media path".to_owned()))?
                        .to_owned();
                    if !media_paths.contains(&file_path) {
                        media_paths.push(file_path);
                    }
                    format!("{} [sound:{}]", note.front, name)
                }
            };
            // A guid from the content keeps a re-import an update, not a copy.
            let guid = format!(
                "kotoba-{:016x}",
                stable_hash(&[deck.as_str(), &note.front, &note.back])
            );
            let anki_note = Note::new(model.clone(), vec![&front, &note.back])
                .map_err(|e| ExportError::Api(format!("note build: {e}")))?
                .tags(["kotoba"])
                .guid(guid);
            package_deck.add_note(anki_note);
        }

        let out_path = self
            .path
            .to_str()
            .ok_or_else(|| ExportError::Api("non-UTF-8 output path".to_owned()))?;
        let media_refs: Vec<&str> = media_paths.iter().map(String::as_str).collect();
        let write_result = Package::new(vec![package_deck], media_refs)
            .and_then(|mut package| package.write_to_file(out_path))
            .map_err(|e| ExportError::Api(format!("deck package write: {e}")));
        let _ = std::fs::remove_dir_all(&media_dir);
        write_result?;

        tracing::info!(
            target: "kotoba::anki",
            notes = pending.len(),
            path = %self.path.display(),
            "deck package written"
        );
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::domain::anki::CardDirection;
    use crate::domain::language::LanguageCode;
    use crate::domain::subtitle::DialogueText;

    fn card(front: &str, back: &str) -> AnkiCard {
        AnkiCard::new(
            CardDirection::new(LanguageCode::japanese(), LanguageCode::english()).unwrap(),
            DialogueText::new(front).unwrap(),
            DialogueText::new(back).unwrap(),
        )
    }

    #[tokio::test]
    async fn writes_a_zip_shaped_package_with_audio() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.apkg");
        let exporter = ApkgFileExporter::at_path(path.clone());
        let deck = DeckName::new("kotoba-test").unwrap();

        exporter.prepare(&deck).await.unwrap();
        let clip = AudioClip::new(b"mp3-bytes".to_vec()).unwrap();
        exporter
            .add_card(&deck, &card("こんにちは", "Hello"), Some(&clip))
            .await
            .unwrap();
        exporter
            .add_card(&deck, &card("さようなら", "Goodbye"), None)
            .await
            .unwrap();
        exporter.finish(&deck).await.unwrap();

        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.len() > 100, "package suspiciously small");
        assert_eq!(&bytes[0..2], b"PK", "not a zip archive");
    }

    #[test]
    fn html_metacharacters_survive_onto_the_card() {
        assert_eq!(field_html("a<b>&c\nd"), "a&lt;b&gt;&amp;c<br>d");
    }
}
