use std::sync::Mutex;

use async_trait::async_trait;
use kotoba::domain::language::LanguageCode;
use kotoba::domain::speech::AudioClip;
use kotoba::domain::subtitle::DialogueText;
use kotoba::ports::speech_synthesizer::{SpeechError, SpeechSynthesizer};

/// Deterministic bytes per (language, text) so steps can assert a note's
/// audio voices exactly its front line.
pub fn fake_voice_bytes(language: &LanguageCode, text: &DialogueText) -> Vec<u8> {
    format!("voice:{}:{}", language.as_str(), text.as_str()).into_bytes()
}

#[derive(Debug, Default)]
pub struct FakeSpeechSynthesizer {
    calls: Mutex<Vec<(String, String)>>,
}

impl FakeSpeechSynthesizer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn call_count(&self) -> usize {
        self.calls.lock().expect("fake speech mutex poisoned").len()
    }
}

#[async_trait]
impl SpeechSynthesizer for FakeSpeechSynthesizer {
    async fn synthesize(
        &self,
        text: &DialogueText,
        language: &LanguageCode,
    ) -> Result<AudioClip, SpeechError> {
        self.calls
            .lock()
            .expect("fake speech mutex poisoned")
            .push((language.as_str().to_owned(), text.as_str().to_owned()));
        AudioClip::new(fake_voice_bytes(language, text))
            .map_err(|e| SpeechError::Decode(e.to_string()))
    }
}
