use async_trait::async_trait;

use crate::domain::transcript::TranscriptEntry;

#[derive(Debug, Clone, thiserror::Error)]
pub enum TranscriptStoreError {
    #[error("no data directory available on this platform")]
    NoDataDir,
    #[error("transcript I/O failed: {0}")]
    Io(String),
    #[error("transcript decode failed: {0}")]
    Decode(String),
}

/// Where the session transcript lives between the play session and the Anki
/// review — the worker appends, the review UI loads and clears.
#[async_trait]
pub trait TranscriptStore: Send + Sync {
    async fn append(&self, entry: &TranscriptEntry) -> Result<(), TranscriptStoreError>;
    async fn load(&self) -> Result<Vec<TranscriptEntry>, TranscriptStoreError>;
    async fn clear(&self) -> Result<(), TranscriptStoreError>;
}
