mod dialogue_judge;
mod dialogue_streamer;
mod openai_compat;
mod schema;
mod upload_image;
mod wire;

use std::sync::Arc;

use parking_lot::RwLock;

use crate::domain::glossary::Glossary;
use crate::domain::provider::{ApiKey, ProviderConfig, ProviderKind};
use crate::ports::dialogue_translator::TranslateError;

pub use dialogue_judge::OpenAiCompatJudge;
pub use dialogue_streamer::DialogueStreamer;
pub use openai_compat::OpenAiCompatible;
pub use schema::{game_preamble, glossary_preamble, system_prompt};

const OPENROUTER_REFERER: &str = "https://github.com/kotoba-overlay/kotoba";
const OPENROUTER_TITLE: &str = "kotoba";

/// Build the dialogue translator for the configured provider. Both current
/// providers speak the OpenAI chat-completions dialect; they differ only in
/// base URL, credentials, and the attribution headers OpenRouter recommends.
pub fn build(
    config: &ProviderConfig,
    api_key: ApiKey,
    glossary: Option<Arc<RwLock<Glossary>>>,
) -> Result<Arc<OpenAiCompatible>, TranslateError> {
    let extra_headers = match config.kind() {
        ProviderKind::OpenAi => Vec::new(),
        ProviderKind::OpenRouter => vec![
            ("HTTP-Referer".to_owned(), OPENROUTER_REFERER.to_owned()),
            ("X-Title".to_owned(), OPENROUTER_TITLE.to_owned()),
        ],
    };
    let mut adapter = OpenAiCompatible::new(
        config.base_url(),
        api_key,
        config.model().clone(),
        extra_headers,
    )?;
    if let Some(g) = glossary {
        adapter = adapter.with_glossary(g);
    }
    Ok(Arc::new(adapter))
}
