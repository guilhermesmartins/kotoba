use async_trait::async_trait;
use serde::Deserialize;

use crate::domain::provider::{ApiKey, BaseUrl, ProviderConfig, ProviderKind};
use crate::domain::settings::ModelName;
use crate::domain::transcript::{LineVerdict, TranscriptEntry};
use crate::ports::dialogue_judge::{DialogueJudge, JudgeError};

/// One request judges this many lines; a long session goes out in slices so
/// no single prompt outgrows the model's patience.
const LINES_PER_REQUEST: usize = 80;

const SYSTEM_PROMPT: &str = "You are cleaning a transcript captured off a video game's screen. \
Each numbered line is the original text of something that appeared on screen. \
Decide for each line whether it is DIALOGUE — a character speaking, narration, \
story text — or CHROME — menu items, button prompts, control hints, tutorials, \
ability/attack/skill/item names, quest titles, HUD or system messages. \
Respond with only a JSON array, one object per line, like \
[{\"i\":0,\"keep\":true},{\"i\":1,\"keep\":false}] where keep=true means DIALOGUE. \
Cover every index you were given.";

/// Text-only classification over the same chat-completions dialect the
/// translator speaks, so whichever provider translates also revises.
pub struct OpenAiCompatJudge {
    client: reqwest::Client,
    base_url: BaseUrl,
    api_key: ApiKey,
    model: ModelName,
    extra_headers: Vec<(String, String)>,
}

impl OpenAiCompatJudge {
    pub fn build(config: &ProviderConfig, api_key: ApiKey) -> Result<Self, JudgeError> {
        let extra_headers = match config.kind() {
            ProviderKind::OpenAi => Vec::new(),
            ProviderKind::OpenRouter => vec![
                (
                    "HTTP-Referer".to_owned(),
                    "https://github.com/kotoba-overlay/kotoba".to_owned(),
                ),
                ("X-Title".to_owned(), "kotoba".to_owned()),
            ],
        };
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .map_err(|e| JudgeError::Http(format!("client build: {e}")))?;
        Ok(Self {
            client,
            base_url: config.base_url().clone(),
            api_key,
            model: config.model().clone(),
            extra_headers,
        })
    }

    async fn judge_slice(
        &self,
        entries: &[TranscriptEntry],
    ) -> Result<Vec<LineVerdict>, JudgeError> {
        let numbered: Vec<serde_json::Value> = entries
            .iter()
            .enumerate()
            .map(|(i, entry)| serde_json::json!({"i": i, "text": entry.identity()}))
            .collect();
        let body = serde_json::json!({
            "model": self.model.as_str(),
            "messages": [
                {"role": "system", "content": SYSTEM_PROMPT},
                {"role": "user", "content": serde_json::Value::Array(numbered).to_string()},
            ],
        });

        let url = format!("{}/chat/completions", self.base_url.as_str());
        let mut request = self
            .client
            .post(&url)
            .bearer_auth(self.api_key.expose())
            .json(&body);
        for (name, value) in &self.extra_headers {
            request = request.header(name, value);
        }
        let response = request
            .send()
            .await
            .map_err(|e| JudgeError::Http(e.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(JudgeError::Api {
                status: status.as_u16(),
                body,
            });
        }
        let reply: ChatReply = response
            .json()
            .await
            .map_err(|e| JudgeError::Decode(e.to_string()))?;
        let content = reply
            .choices
            .first()
            .map(|c| c.message.content.as_str())
            .unwrap_or_default();
        Ok(parse_verdicts(content, entries.len()))
    }
}

#[derive(Deserialize)]
struct ChatReply {
    choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatMessage,
}

#[derive(Deserialize)]
struct ChatMessage {
    content: String,
}

#[derive(Deserialize)]
struct RawVerdict {
    i: usize,
    keep: bool,
}

/// Lenient on purpose: the array is fished out of whatever prose or code
/// fence surrounds it, and any line the model failed to cover stays
/// dialogue — revision must never silently eat a line.
fn parse_verdicts(content: &str, line_count: usize) -> Vec<LineVerdict> {
    let mut verdicts = vec![LineVerdict::Dialogue; line_count];
    let array = match (content.find('['), content.rfind(']')) {
        (Some(start), Some(end)) if start < end => &content[start..=end],
        (Some(_), Some(_)) | (Some(_), None) | (None, Some(_)) | (None, None) => return verdicts,
    };
    let Ok(raw) = serde_json::from_str::<Vec<RawVerdict>>(array) else {
        tracing::warn!(target: "kotoba::judge", "unparseable verdicts; keeping every line");
        return verdicts;
    };
    for verdict in raw {
        if let Some(slot) = verdicts.get_mut(verdict.i) {
            *slot = if verdict.keep {
                LineVerdict::Dialogue
            } else {
                LineVerdict::Noise
            };
        }
    }
    verdicts
}

#[async_trait]
impl DialogueJudge for OpenAiCompatJudge {
    async fn judge(&self, entries: &[TranscriptEntry]) -> Result<Vec<LineVerdict>, JudgeError> {
        let mut verdicts = Vec::with_capacity(entries.len());
        for slice in entries.chunks(LINES_PER_REQUEST) {
            verdicts.extend(self.judge_slice(slice).await?);
        }
        Ok(verdicts)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn verdicts_are_fished_out_of_a_code_fence() {
        let content = "Here you go:\n```json\n[{\"i\":0,\"keep\":true},{\"i\":1,\"keep\":false}]\n```";
        assert_eq!(
            parse_verdicts(content, 2),
            vec![LineVerdict::Dialogue, LineVerdict::Noise]
        );
    }

    #[test]
    fn garbage_keeps_every_line() {
        assert_eq!(
            parse_verdicts("no json here", 2),
            vec![LineVerdict::Dialogue, LineVerdict::Dialogue]
        );
    }

    #[test]
    fn an_uncovered_index_stays_dialogue() {
        let content = "[{\"i\":1,\"keep\":false}]";
        assert_eq!(
            parse_verdicts(content, 3),
            vec![LineVerdict::Dialogue, LineVerdict::Noise, LineVerdict::Dialogue]
        );
    }

    #[test]
    fn an_out_of_range_index_is_ignored() {
        let content = "[{\"i\":9,\"keep\":false}]";
        assert_eq!(parse_verdicts(content, 1), vec![LineVerdict::Dialogue]);
    }
}
