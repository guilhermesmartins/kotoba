use async_trait::async_trait;

use crate::domain::language::LanguageCode;
use crate::domain::speech::AudioClip;
use crate::domain::subtitle::DialogueText;

#[derive(Debug, Clone, thiserror::Error)]
pub enum SpeechError {
    #[error("HTTP request failed: {0}")]
    Http(String),
    #[error("API returned {status}: {body}")]
    Api { status: u16, body: String },
    #[error("response decode failed: {0}")]
    Decode(String),
}

/// Turns one line of text into spoken audio. The language is a hint for
/// pronunciation, not a translation request — the text is already in it.
#[async_trait]
pub trait SpeechSynthesizer: Send + Sync {
    async fn synthesize(
        &self,
        text: &DialogueText,
        language: &LanguageCode,
    ) -> Result<AudioClip, SpeechError>;
}
