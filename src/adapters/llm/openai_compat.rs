use std::sync::Arc;

use async_trait::async_trait;
use futures::StreamExt;
use parking_lot::RwLock;
use serde::Deserialize;
use serde_json::json;

use crate::adapters::llm::dialogue_streamer::DialogueStreamer;
use crate::adapters::llm::schema;
use crate::adapters::llm::upload_image::UploadImage;
use crate::adapters::llm::wire::WireDialogue;
use crate::domain::dialogue::DialogueTranslation;
use crate::domain::game_context::GameContext;
use crate::domain::glossary::Glossary;
use crate::domain::language::LanguageCode;
use crate::domain::provider::{ApiKey, BaseUrl};
use crate::domain::settings::ModelName;
use crate::domain::subtitle::Subtitle;
use crate::ports::dialogue_translator::{
    DialogueTranslator, PartialDialogueCallback, TranslateError,
};

fn codes_for_log(targets: &[LanguageCode]) -> String {
    targets
        .iter()
        .map(LanguageCode::as_str)
        .collect::<Vec<_>>()
        .join(",")
}

/// One HTTP adapter serves every OpenAI-compatible provider (OpenAI,
/// OpenRouter, local proxies): same `/chat/completions` wire shape, only the
/// base URL and extra headers differ.
pub struct OpenAiCompatible {
    client: reqwest::Client,
    endpoint: String,
    api_key: ApiKey,
    model: ModelName,
    extra_headers: Vec<(String, String)>,
    glossary: Option<Arc<RwLock<Glossary>>>,
}

impl std::fmt::Debug for OpenAiCompatible {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiCompatible")
            .field("endpoint", &self.endpoint)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

impl OpenAiCompatible {
    pub fn new(
        base_url: &BaseUrl,
        api_key: ApiKey,
        model: ModelName,
        extra_headers: Vec<(String, String)>,
    ) -> Result<Self, TranslateError> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .map_err(|e| TranslateError::Http(format!("build client: {e}")))?;
        Ok(Self {
            client,
            endpoint: format!("{}/chat/completions", base_url.as_str()),
            api_key,
            model,
            extra_headers,
            glossary: None,
        })
    }

    pub fn with_glossary(mut self, glossary: Arc<RwLock<Glossary>>) -> Self {
        self.glossary = Some(glossary);
        self
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn model_name(&self) -> &ModelName {
        &self.model
    }

    fn system_prompt(
        &self,
        targets: &[LanguageCode],
        game: Option<&GameContext>,
        prior: Option<&Subtitle>,
    ) -> String {
        let codes: Vec<&str> = targets.iter().map(LanguageCode::as_str).collect();
        let primary = codes.first().copied().unwrap_or("en");
        let base = schema::system_prompt(&codes);
        let game_part = game.map(schema::game_preamble).unwrap_or_default();
        let prior_part = prior.map(schema::prior_line_preamble).unwrap_or_default();
        let glossary_part = match self.glossary.as_ref() {
            Some(g) => {
                let guard = g.read();
                schema::glossary_preamble(&guard, primary)
            }
            None => String::new(),
        };
        format!("{game_part}{prior_part}{glossary_part}{base}")
    }

    fn build_body(
        &self,
        image: &UploadImage,
        targets: &[LanguageCode],
        game: Option<&GameContext>,
        prior: Option<&Subtitle>,
        stream: bool,
    ) -> serde_json::Value {
        let data_url = image.data_url();
        json!({
            "model": self.model.as_str(),
            "stream": stream,
            "messages": [
                {
                    "role": "system",
                    "content": self.system_prompt(targets, game, prior)
                },
                {
                    "role": "user",
                    "content": [
                        { "type": "image_url", "image_url": { "url": data_url } },
                        { "type": "text", "text": "Find and translate the main dialogue or subtitle in this frame." }
                    ]
                }
            ],
            "response_format": {
                "type": "json_schema",
                "json_schema": {
                    "name": "dialogue",
                    "strict": true,
                    "schema": schema::dialogue_schema()
                }
            }
        })
    }

    fn request(&self, body: &serde_json::Value) -> reqwest::RequestBuilder {
        let mut req = self
            .client
            .post(&self.endpoint)
            .bearer_auth(self.api_key.expose())
            .header("content-type", "application/json")
            .json(body);
        for (name, value) in &self.extra_headers {
            req = req.header(name, value);
        }
        req
    }
}

#[async_trait]
impl DialogueTranslator for OpenAiCompatible {
    async fn translate(
        &self,
        png_bytes: &[u8],
        targets: &[LanguageCode],
        game: Option<&GameContext>,
        prior: Option<&Subtitle>,
    ) -> Result<DialogueTranslation, TranslateError> {
        let image = UploadImage::from_png(png_bytes);
        tracing::info!(
            target: "kotoba::llm",
            model = %self.model.as_str(),
            endpoint = %self.endpoint,
            lang = %codes_for_log(targets),
            captured_bytes = png_bytes.len(),
            bytes = image.bytes.len(),
            prior = prior.is_some(),
            "POST chat.completions (non-streaming)"
        );
        let body = self.build_body(&image, targets, game, prior, false);
        let resp = self
            .request(&body)
            .send()
            .await
            .map_err(|e| TranslateError::Http(format!("request failed: {e}")))?;

        let status = resp.status();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| TranslateError::Http(format!("read body: {e}")))?;
        if !status.is_success() {
            return Err(TranslateError::Api {
                status: status.as_u16(),
                body: String::from_utf8_lossy(&bytes).into_owned(),
            });
        }

        let parsed: ChatResponse = serde_json::from_slice(&bytes)
            .map_err(|e| TranslateError::Decode(format!("chat envelope: {e}")))?;
        let content = parsed
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .ok_or_else(|| TranslateError::Decode("no message content".into()))?;

        let wire: WireDialogue = serde_json::from_str(&content)
            .map_err(|e| TranslateError::Decode(format!("decode dialogue JSON: {e}")))?;
        Ok(wire.into_domain(targets))
    }

    async fn translate_streaming(
        &self,
        png_bytes: &[u8],
        targets: &[LanguageCode],
        game: Option<&GameContext>,
        prior: Option<&Subtitle>,
        on_partial: PartialDialogueCallback,
    ) -> Result<DialogueTranslation, TranslateError> {
        let image = UploadImage::from_png(png_bytes);
        tracing::info!(
            target: "kotoba::llm",
            model = %self.model.as_str(),
            endpoint = %self.endpoint,
            lang = %codes_for_log(targets),
            captured_bytes = png_bytes.len(),
            bytes = image.bytes.len(),
            prior = prior.is_some(),
            "POST chat.completions (streaming)"
        );
        let body = self.build_body(&image, targets, game, prior, true);
        let resp = self
            .request(&body)
            .header("accept", "text/event-stream")
            .send()
            .await
            .map_err(|e| TranslateError::Http(format!("request failed: {e}")))?;

        let status = resp.status();
        if !status.is_success() {
            let body_text = resp.text().await.unwrap_or_default();
            tracing::error!(target: "kotoba::llm", status = %status, body = %body_text, "streaming error");
            return Err(TranslateError::Api {
                status: status.as_u16(),
                body: body_text,
            });
        }

        let mut stream = resp.bytes_stream();
        let mut sse_buffer = String::new();
        let mut streamer = DialogueStreamer::new();

        while let Some(chunk_result) = stream.next().await {
            let chunk = chunk_result
                .map_err(|e| TranslateError::Http(format!("read stream chunk: {e}")))?;
            let chunk_str = std::str::from_utf8(&chunk)
                .map_err(|e| TranslateError::Decode(format!("utf-8 in stream: {e}")))?;
            sse_buffer.push_str(chunk_str);

            while let Some((event_end, drain_to)) = find_event_boundary(&sse_buffer) {
                let event_raw = sse_buffer[..event_end].to_owned();
                sse_buffer.drain(..drain_to);

                for line in event_raw.lines() {
                    let Some(data) = line.strip_prefix("data: ") else {
                        continue;
                    };
                    if data == "[DONE]" {
                        continue;
                    }
                    let parsed: Result<StreamEvent, _> = serde_json::from_str(data);
                    match parsed {
                        Err(e) => {
                            tracing::warn!(target: "kotoba::llm", error = %e, "drop unparseable stream event");
                        }
                        Ok(ev) => {
                            if let Some(delta) =
                                ev.choices.into_iter().next().and_then(|c| c.delta.content)
                                && let Some(partial) = streamer.push(&delta)
                            {
                                on_partial(&partial);
                            }
                        }
                    }
                }
            }
        }

        let content = streamer.buffer();
        let wire: WireDialogue = serde_json::from_str(content).map_err(|e| {
            let preview = &content[..content.len().min(400)];
            tracing::error!(target: "kotoba::llm", error = %e, preview = %preview, "failed to decode final dialogue JSON");
            TranslateError::Decode(format!("decode dialogue JSON: {e}"))
        })?;
        Ok(wire.into_domain(targets))
    }
}

fn find_event_boundary(buf: &str) -> Option<(usize, usize)> {
    if let Some(idx) = buf.find("\r\n\r\n") {
        return Some((idx, idx + 4));
    }
    if let Some(idx) = buf.find("\n\n") {
        return Some((idx, idx + 2));
    }
    None
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(Debug, Deserialize)]
struct Choice {
    message: Message,
}

#[derive(Debug, Deserialize)]
struct Message {
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct StreamEvent {
    choices: Vec<StreamChoice>,
}

#[derive(Debug, Deserialize)]
struct StreamChoice {
    delta: StreamDelta,
}

#[derive(Debug, Deserialize)]
struct StreamDelta {
    #[serde(default)]
    content: Option<String>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::domain::game_context::{ProcessName, WindowTitle};
    use crate::domain::glossary::GlossaryEntry;
    use crate::domain::provider::ProviderKind;

    fn fixture() -> OpenAiCompatible {
        OpenAiCompatible::new(
            &ProviderKind::OpenAi.default_base_url(),
            ApiKey::new("test-key").unwrap(),
            ModelName::new("gpt-4.1").unwrap(),
            Vec::new(),
        )
        .unwrap()
    }

    #[test]
    fn endpoint_appends_chat_completions() {
        assert_eq!(
            fixture().endpoint(),
            "https://api.openai.com/v1/chat/completions"
        );
    }

    #[test]
    fn prompt_has_no_glossary_or_game_when_unset() {
        let prompt = fixture().system_prompt(&[LanguageCode::english()], None, None);
        assert!(!prompt.contains("personal glossary"));
        assert!(!prompt.contains("You are translating the game"));
    }

    #[test]
    fn prompt_lists_every_target_language_in_order() {
        let targets = vec![
            LanguageCode::new("ru").unwrap(),
            LanguageCode::new("en").unwrap(),
        ];
        let prompt = fixture().system_prompt(&targets, None, None);
        assert!(prompt.contains("ru, en"), "prompt was: {prompt}");
        // The speaker is named per language now, not once for the primary.
        assert!(prompt.contains("EVERY translations entry's `speaker`"));
    }

    #[test]
    fn prompt_injects_game_context() {
        let game = GameContext::new(
            Some(ProcessName::new("ed85.exe").unwrap()),
            Some(WindowTitle::new("Trails into Reverie").unwrap()),
        )
        .unwrap();
        let prompt = fixture().system_prompt(&[LanguageCode::english()], Some(&game), None);
        assert!(prompt.contains("Trails into Reverie"));
        assert!(prompt.contains("ed85.exe"));
    }

    #[test]
    fn prompt_injects_glossary_entries() {
        let g = Glossary::new(vec![
            GlossaryEntry::new("ナルト", "Naruto", Some("main char")).unwrap(),
        ]);
        let adapter = fixture().with_glossary(Arc::new(RwLock::new(g)));
        let prompt = adapter.system_prompt(&[LanguageCode::english()], None, None);
        assert!(prompt.contains("Naruto"));
        assert!(prompt.contains("personal glossary"));
    }

    #[test]
    fn glossary_reload_via_rwlock_is_visible_to_next_prompt() {
        let g = Arc::new(RwLock::new(Glossary::default()));
        let adapter = fixture().with_glossary(Arc::clone(&g));
        let p1 = adapter.system_prompt(&[LanguageCode::english()], None, None);
        assert!(!p1.contains("personal glossary"));
        g.write()
            .push(GlossaryEntry::new("ナルト", "Naruto", None).unwrap());
        let p2 = adapter.system_prompt(&[LanguageCode::english()], None, None);
        assert!(p2.contains("Naruto"));
    }
}
