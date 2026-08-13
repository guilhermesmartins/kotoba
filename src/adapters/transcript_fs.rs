use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use crate::domain::language::LanguageCode;
use crate::domain::subtitle::{
    DialogueText, OriginalText, SpeakerName, Subtitle, TranslatedLine, Translations,
};
use crate::domain::transcript::TranscriptEntry;
use crate::ports::transcript_store::{TranscriptStore, TranscriptStoreError};

/// Append-only JSON-lines file. One line per revealed subtitle, so the
/// worker can keep appending while a review reads a consistent prefix, and a
/// crash at worst truncates the final line.
pub struct FsTranscriptStore {
    path: PathBuf,
}

impl FsTranscriptStore {
    pub fn at_path(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn at_project_dirs() -> Result<Self, TranscriptStoreError> {
        let dirs = directories::ProjectDirs::from("dev", "user", "kotoba")
            .ok_or(TranscriptStoreError::NoDataDir)?;
        Ok(Self {
            path: dirs.data_dir().join("transcript.jsonl"),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[async_trait]
impl TranscriptStore for FsTranscriptStore {
    async fn append(&self, entry: &TranscriptEntry) -> Result<(), TranscriptStoreError> {
        if let Some(parent) = self.path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| TranscriptStoreError::Io(format!("mkdir {}: {e}", parent.display())))?;
        }
        let mut line = serde_json::to_vec(&EntryJson::from_domain(entry))
            .map_err(|e| TranscriptStoreError::Decode(format!("encode: {e}")))?;
        line.push(b'\n');
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .await
            .map_err(|e| TranscriptStoreError::Io(format!("open {}: {e}", self.path.display())))?;
        file.write_all(&line)
            .await
            .map_err(|e| TranscriptStoreError::Io(format!("write {}: {e}", self.path.display())))?;
        Ok(())
    }

    async fn load(&self) -> Result<Vec<TranscriptEntry>, TranscriptStoreError> {
        let text = match tokio::fs::read_to_string(&self.path).await {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(TranscriptStoreError::Io(format!(
                    "read {}: {e}",
                    self.path.display()
                )));
            }
        };
        // A line a crash cut short should not cost the whole session's review.
        let mut entries = Vec::new();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            match serde_json::from_str::<EntryJson>(line).map(EntryJson::into_domain) {
                Ok(Some(entry)) => entries.push(entry),
                Ok(None) | Err(_) => {
                    tracing::warn!(
                        target: "kotoba::transcript",
                        "skipping an unreadable transcript line"
                    );
                }
            }
        }
        Ok(entries)
    }

    async fn clear(&self) -> Result<(), TranscriptStoreError> {
        match tokio::fs::remove_file(&self.path).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(TranscriptStoreError::Io(format!(
                "remove {}: {e}",
                self.path.display()
            ))),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct EntryJson {
    source_language: String,
    #[serde(default)]
    original: Option<String>,
    lines: Vec<LineJson>,
}

#[derive(Debug, Serialize, Deserialize)]
struct LineJson {
    language: String,
    #[serde(default)]
    speaker: Option<String>,
    text: String,
}

impl EntryJson {
    fn from_domain(entry: &TranscriptEntry) -> Self {
        Self {
            source_language: entry.source_language().as_str().to_owned(),
            original: entry
                .subtitle()
                .original()
                .map(|o| o.as_str().to_owned()),
            lines: entry
                .subtitle()
                .translations()
                .iter()
                .map(|line| LineJson {
                    language: line.language().as_str().to_owned(),
                    speaker: line.speaker().map(|s| s.as_str().to_owned()),
                    text: line.text().as_str().to_owned(),
                })
                .collect(),
        }
    }

    fn into_domain(self) -> Option<TranscriptEntry> {
        let source_language = LanguageCode::new(&self.source_language).ok()?;
        let lines = self
            .lines
            .iter()
            .filter_map(|line| {
                Some(
                    TranslatedLine::new(
                        LanguageCode::new(&line.language).ok()?,
                        DialogueText::new(&line.text).ok()?,
                    )
                    .with_speaker(line.speaker.as_deref().and_then(|s| SpeakerName::new(s).ok())),
                )
            })
            .collect();
        let translations = Translations::new(lines).ok()?;
        let subtitle = Subtitle::builder()
            .translations(translations)
            .maybe_original(self.original.as_deref().and_then(|o| OriginalText::new(o).ok()))
            .build();
        Some(TranscriptEntry::new(source_language, subtitle))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn entry(original: &str, en: &str) -> TranscriptEntry {
        let subtitle = Subtitle::builder()
            .translations(Translations::single(
                TranslatedLine::new(
                    LanguageCode::english(),
                    DialogueText::new(en).unwrap(),
                )
                .with_speaker(SpeakerName::new("Claire").ok()),
            ))
            .original(OriginalText::new(original).unwrap())
            .build();
        TranscriptEntry::new(LanguageCode::japanese(), subtitle)
    }

    #[tokio::test]
    async fn append_load_clear_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = FsTranscriptStore::at_path(dir.path().join("transcript.jsonl"));

        assert!(store.load().await.unwrap().is_empty());

        store.append(&entry("こんにちは", "Hello")).await.unwrap();
        store.append(&entry("さようなら", "Goodbye")).await.unwrap();

        let loaded = store.load().await.unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].identity(), "こんにちは");
        assert_eq!(loaded[0].subtitle().speaker().unwrap().as_str(), "Claire");
        assert_eq!(loaded[1].subtitle().dialogue().as_str(), "Goodbye");

        store.clear().await.unwrap();
        assert!(store.load().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_truncated_last_line_does_not_lose_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transcript.jsonl");
        let store = FsTranscriptStore::at_path(path.clone());
        store.append(&entry("こんにちは", "Hello")).await.unwrap();
        let mut bytes = tokio::fs::read(&path).await.unwrap();
        bytes.extend_from_slice(b"{\"source_language\":\"ja\",\"lin");
        tokio::fs::write(&path, bytes).await.unwrap();

        let loaded = store.load().await.unwrap();
        assert_eq!(loaded.len(), 1);
    }
}
