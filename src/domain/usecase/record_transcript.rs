use std::sync::Arc;

use crate::domain::language::LanguageCode;
use crate::domain::subtitle::Subtitle;
use crate::domain::transcript::TranscriptEntry;
use crate::ports::transcript_store::{TranscriptStore, TranscriptStoreError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorded {
    Appended,
    /// The line just recorded again — a re-reveal of the same dialogue (a
    /// cache hit, a manual re-translate) is one study line, not two.
    DuplicateSkipped,
}

pub struct RecordTranscript {
    store: Arc<dyn TranscriptStore>,
    last_line: Option<String>,
}

impl std::fmt::Debug for RecordTranscript {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordTranscript")
            .field("last_line", &self.last_line)
            .finish_non_exhaustive()
    }
}

impl RecordTranscript {
    pub fn new(store: Arc<dyn TranscriptStore>) -> Self {
        Self {
            store,
            last_line: None,
        }
    }

    pub async fn record(
        &mut self,
        source_language: &LanguageCode,
        subtitle: &Subtitle,
    ) -> Result<Recorded, TranscriptStoreError> {
        let entry = TranscriptEntry::new(source_language.clone(), subtitle.clone());
        let key = entry.identity().to_owned();
        if self.last_line.as_deref() == Some(key.as_str()) {
            return Ok(Recorded::DuplicateSkipped);
        }
        self.store.append(&entry).await?;
        self.last_line = Some(key);
        Ok(Recorded::Appended)
    }
}
