use std::sync::Mutex;

use async_trait::async_trait;
use kotoba::domain::transcript::TranscriptEntry;
use kotoba::ports::transcript_store::{TranscriptStore, TranscriptStoreError};

#[derive(Debug, Default)]
pub struct FakeTranscriptStore {
    entries: Mutex<Vec<TranscriptEntry>>,
}

impl FakeTranscriptStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn count(&self) -> usize {
        self.entries
            .lock()
            .expect("fake transcript mutex poisoned")
            .len()
    }
}

#[async_trait]
impl TranscriptStore for FakeTranscriptStore {
    async fn append(&self, entry: &TranscriptEntry) -> Result<(), TranscriptStoreError> {
        self.entries
            .lock()
            .expect("fake transcript mutex poisoned")
            .push(entry.clone());
        Ok(())
    }

    async fn load(&self) -> Result<Vec<TranscriptEntry>, TranscriptStoreError> {
        Ok(self
            .entries
            .lock()
            .expect("fake transcript mutex poisoned")
            .clone())
    }

    async fn clear(&self) -> Result<(), TranscriptStoreError> {
        self.entries
            .lock()
            .expect("fake transcript mutex poisoned")
            .clear();
        Ok(())
    }
}
