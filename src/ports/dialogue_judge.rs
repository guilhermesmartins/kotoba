use async_trait::async_trait;

use crate::domain::transcript::{LineVerdict, TranscriptEntry};

#[derive(Debug, Clone, thiserror::Error)]
pub enum JudgeError {
    #[error("HTTP request failed: {0}")]
    Http(String),
    #[error("API returned {status}: {body}")]
    Api { status: u16, body: String },
    #[error("response decode failed: {0}")]
    Decode(String),
}

/// Tells spoken dialogue apart from the game's chrome. One verdict per entry,
/// in the same order.
#[async_trait]
pub trait DialogueJudge: Send + Sync {
    async fn judge(&self, entries: &[TranscriptEntry]) -> Result<Vec<LineVerdict>, JudgeError>;
}
