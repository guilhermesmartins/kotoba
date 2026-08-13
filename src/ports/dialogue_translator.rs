use std::sync::Arc;

use async_trait::async_trait;

use crate::domain::dialogue::DialogueTranslation;
use crate::domain::game_context::GameContext;
use crate::domain::language::LanguageCode;

#[derive(Debug, Clone, thiserror::Error)]
pub enum TranslateError {
    #[error("HTTP request failed: {0}")]
    Http(String),
    #[error("API returned {status}: {body}")]
    Api { status: u16, body: String },
    #[error("response decode failed: {0}")]
    Decode(String),
}

/// A snapshot of the dialogue fields extracted so far from the model's
/// streaming response. `translation_so_far` grows monotonically; speaker and
/// original appear once their JSON string values start arriving.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PartialDialogue {
    pub speaker: Option<String>,
    pub original: Option<String>,
    pub translation_so_far: String,
}

pub type PartialDialogueCallback = Arc<dyn Fn(&PartialDialogue) + Send + Sync>;

#[async_trait]
pub trait DialogueTranslator: Send + Sync {
    async fn translate(
        &self,
        png_bytes: &[u8],
        targets: &[LanguageCode],
        game: Option<&GameContext>,
    ) -> Result<DialogueTranslation, TranslateError>;

    async fn translate_streaming(
        &self,
        png_bytes: &[u8],
        targets: &[LanguageCode],
        game: Option<&GameContext>,
        on_partial: PartialDialogueCallback,
    ) -> Result<DialogueTranslation, TranslateError> {
        let _ = on_partial;
        self.translate(png_bytes, targets, game).await
    }
}
