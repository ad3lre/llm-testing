//! Anthropic (Claude) streaming client over the Messages SSE API.

use async_trait::async_trait;
use futures::StreamExt;
use serde_json::{json, Value};

use crate::sse::SseDecoder;
use crate::{LlmClient, LlmError, Message, Role, TokenStream};

#[derive(Clone)]
pub struct AnthropicClient {
    http: reqwest::Client,
    api_key: String,
    model: String,
}

impl AnthropicClient {
    pub fn new(api_key: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::new(),
            api_key: api_key.into(),
            model: model.into(),
        }
    }

    pub fn from_env() -> Result<Self, LlmError> {
        let api_key =
            std::env::var("ANTHROPIC_API_KEY").map_err(|_| LlmError::MissingApiKey("anthropic"))?;
        let model = std::env::var("ANTHROPIC_MODEL").unwrap_or_else(|_| "claude-sonnet-4-5".into());
        Ok(Self::new(api_key, model))
    }
}

#[async_trait]
impl LlmClient for AnthropicClient {
    async fn stream_response(&self, messages: &[Message]) -> Result<TokenStream, LlmError> {
        // Anthropic takes the system prompt as a top-level field.
        let system: String = messages
            .iter()
            .filter(|m| m.role == Role::System)
            .map(|m| m.content.clone())
            .collect::<Vec<_>>()
            .join("\n");

        let turns: Vec<Value> = messages
            .iter()
            .filter(|m| m.role != Role::System)
            .map(|m| json!({ "role": m.role.as_str(), "content": m.content }))
            .collect();

        let body = json!({
            "model": self.model,
            "max_tokens": 1024,
            "stream": true,
            "system": system,
            "messages": turns,
        });

        let resp = self
            .http
            .post("https://api.anthropic.com/v1/messages")
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await?
            .error_for_status()?;

        let mut bytes = resp.bytes_stream();

        let stream = async_stream::try_stream! {
            let mut decoder = SseDecoder::new();
            while let Some(chunk) = bytes.next().await {
                let chunk = chunk?;
                decoder.push(&chunk);

                while let Some(line) = decoder.next_line() {
                    let Some(data) = line.trim().strip_prefix("data:") else { continue };
                    let data = data.trim();
                    if data.is_empty() { continue; }

                    if let Ok(v) = serde_json::from_str::<Value>(data) {
                        if v["type"] == "content_block_delta" {
                            if let Some(text) = v["delta"]["text"].as_str() {
                                if !text.is_empty() {
                                    yield text.to_string();
                                }
                            }
                        }
                    }
                }
            }
        };

        Ok(Box::pin(stream))
    }

    fn provider(&self) -> &'static str {
        "anthropic"
    }
}
