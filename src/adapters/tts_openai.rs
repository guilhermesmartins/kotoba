use async_trait::async_trait;
use serde::Serialize;

use crate::domain::language::LanguageCode;
use crate::domain::provider::ApiKey;
use crate::domain::speech::AudioClip;
use crate::domain::subtitle::DialogueText;
use crate::ports::speech_synthesizer::{SpeechError, SpeechSynthesizer};

const SPEECH_URL: &str = "https://api.openai.com/v1/audio/speech";
const SPEECH_MODEL: &str = "gpt-4o-mini-tts";
const SPEECH_VOICE: &str = "alloy";

/// Card audio always comes from OpenAI's speech endpoint, whichever provider
/// translates — OpenRouter has no TTS route.
pub struct OpenAiSpeechSynthesizer {
    client: reqwest::Client,
    api_key: ApiKey,
}

impl OpenAiSpeechSynthesizer {
    pub fn new(api_key: ApiKey) -> Result<Self, SpeechError> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(|e| SpeechError::Http(format!("client build: {e}")))?;
        Ok(Self { client, api_key })
    }
}

#[derive(Serialize)]
struct SpeechRequest<'a> {
    model: &'static str,
    voice: &'static str,
    input: &'a str,
    response_format: &'static str,
}

#[async_trait]
impl SpeechSynthesizer for OpenAiSpeechSynthesizer {
    async fn synthesize(
        &self,
        text: &DialogueText,
        language: &LanguageCode,
    ) -> Result<AudioClip, SpeechError> {
        // The model reads the text's own language; the code is only for logs.
        tracing::debug!(
            target: "kotoba::tts",
            language = language.as_str(),
            chars = text.as_str().chars().count(),
            "synthesizing card audio"
        );
        let response = self
            .client
            .post(SPEECH_URL)
            .bearer_auth(self.api_key.expose())
            .json(&SpeechRequest {
                model: SPEECH_MODEL,
                voice: SPEECH_VOICE,
                input: text.as_str(),
                response_format: "mp3",
            })
            .send()
            .await
            .map_err(|e| SpeechError::Http(e.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(SpeechError::Api {
                status: status.as_u16(),
                body,
            });
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|e| SpeechError::Http(e.to_string()))?;
        AudioClip::new(bytes.to_vec()).map_err(|e| SpeechError::Decode(e.to_string()))
    }
}
