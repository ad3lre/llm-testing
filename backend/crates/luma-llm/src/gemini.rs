//! Google Gemini streaming client over `streamGenerateContent` (SSE).

use async_trait::async_trait;
use futures::StreamExt;
use serde_json::{json, Value};

use crate::sse::SseDecoder;
use crate::{LlmClient, LlmError, Message, Role, TokenStream};

#[derive(Clone)]
pub struct GeminiClient {
    http: reqwest::Client,
    api_key: String,
    model: String,
}

impl GeminiClient {
    pub fn new(api_key: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::new(),
            api_key: api_key.into(),
            model: model.into(),
        }
    }

    pub fn from_env() -> Result<Self, LlmError> {
        let api_key =
            std::env::var("GEMINI_API_KEY").map_err(|_| LlmError::MissingApiKey("gemini"))?;
        let model = std::env::var("GEMINI_MODEL").unwrap_or_else(|_| "gemini-2.5-pro".into());
        Ok(Self::new(api_key, model))
    }
}

#[async_trait]
impl LlmClient for GeminiClient {
    async fn stream_response(&self, messages: &[Message]) -> Result<TokenStream, LlmError> {
        let system: String = messages
            .iter()
            .filter(|m| m.role == Role::System)
            .map(|m| m.content.clone())
            .collect::<Vec<_>>()
            .join("\n");

        // Gemini maps assistant -> "model".
        let contents: Vec<Value> = messages
            .iter()
            .filter(|m| m.role != Role::System)
            .map(|m| {
                let role = if m.role == Role::Assistant {
                    "model"
                } else {
                    "user"
                };
                json!({ "role": role, "parts": [{ "text": m.content }] })
            })
            .collect();

        let mut body = json!({ "contents": contents });
        if !system.is_empty() {
            body["systemInstruction"] = json!({ "parts": [{ "text": system }] });
        }

        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:streamGenerateContent?alt=sse&key={}",
            self.model, self.api_key
        );

        let resp = self
            .http
            .post(url)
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
                        if let Some(text) =
                            v["candidates"][0]["content"]["parts"][0]["text"].as_str()
                        {
                            if !text.is_empty() {
                                yield text.to_string();
                            }
                        }
                    }
                }
            }
        };

        Ok(Box::pin(stream))
    }

    fn provider(&self) -> &'static str {
        "gemini"
    }
}
