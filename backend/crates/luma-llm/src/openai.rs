//! OpenAI (GPT-5) streaming chat client over the Chat Completions SSE API.

use async_trait::async_trait;
use futures::StreamExt;
use serde_json::{json, Value};

use crate::sse::SseDecoder;
use crate::{LlmClient, LlmError, Message, TokenStream};

#[derive(Clone)]
pub struct OpenAiClient {
    http: reqwest::Client,
    api_key: String,
    base_url: String,
    model: String,
}

impl OpenAiClient {
    pub fn new(
        api_key: impl Into<String>,
        model: impl Into<String>,
        base_url: impl Into<String>,
    ) -> Self {
        Self {
            http: reqwest::Client::new(),
            api_key: api_key.into(),
            base_url: base_url.into(),
            model: model.into(),
        }
    }

    pub fn from_env() -> Result<Self, LlmError> {
        let api_key =
            std::env::var("OPENAI_API_KEY").map_err(|_| LlmError::MissingApiKey("openai"))?;
        let model = std::env::var("OPENAI_MODEL").unwrap_or_else(|_| "gpt-5".into());
        let base_url =
            std::env::var("OPENAI_BASE_URL").unwrap_or_else(|_| "https://api.openai.com/v1".into());
        Ok(Self::new(api_key, model, base_url))
    }
}

#[async_trait]
impl LlmClient for OpenAiClient {
    async fn stream_response(&self, messages: &[Message]) -> Result<TokenStream, LlmError> {
        let body = json!({
            "model": self.model,
            "stream": true,
            "messages": messages
                .iter()
                .map(|m| json!({ "role": m.role.as_str(), "content": m.content }))
                .collect::<Vec<_>>(),
        });

        let resp = self
            .http
            .post(format!("{}/chat/completions", self.base_url))
            .bearer_auth(&self.api_key)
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
                    if data == "[DONE]" { return; }

                    if let Ok(v) = serde_json::from_str::<Value>(data) {
                        if let Some(delta) = v["choices"][0]["delta"]["content"].as_str() {
                            if !delta.is_empty() {
                                yield delta.to_string();
                            }
                        }
                    }
                }
            }
        };

        Ok(Box::pin(stream))
    }

    fn provider(&self) -> &'static str {
        "openai"
    }
}
