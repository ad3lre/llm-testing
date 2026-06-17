//! LLM abstraction with streaming token output.
//!
//! The voice loop begins TTS on the first completed sentence, so streaming is
//! mandatory. [`LlmClient::stream_response`] returns a [`TokenStream`] of
//! incremental text deltas.

mod anthropic;
mod gemini;
mod openai;
mod sse;

pub use anthropic::AnthropicClient;
pub use gemini::GeminiClient;
pub use openai::OpenAiClient;

use std::pin::Pin;

use async_trait::async_trait;
use futures::Stream;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

impl Message {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: Role::System,
            content: content.into(),
        }
    }
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            content: content.into(),
        }
    }
    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: Role::Assistant,
            content: content.into(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("missing api key for provider {0}")]
    MissingApiKey(&'static str),
    #[error("provider error: {0}")]
    Provider(String),
    #[error("not implemented: {0}")]
    NotImplemented(&'static str),
}

/// A stream of text deltas. Concatenating all items yields the full response.
pub type TokenStream = Pin<Box<dyn Stream<Item = Result<String, LlmError>> + Send>>;

/// Common interface across providers.
#[async_trait]
pub trait LlmClient: Send + Sync {
    async fn stream_response(&self, messages: &[Message]) -> Result<TokenStream, LlmError>;

    /// Human-readable provider name (for metrics/logging).
    fn provider(&self) -> &'static str;
}

/// Provider selector, typically sourced from `LLM_PROVIDER`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    OpenAi,
    Anthropic,
    Gemini,
}

impl Provider {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "openai" | "gpt" | "gpt-5" | "ollama" | "local" => Some(Provider::OpenAi),
            "anthropic" | "claude" => Some(Provider::Anthropic),
            "gemini" | "google" => Some(Provider::Gemini),
            _ => None,
        }
    }
}

/// Build a boxed client from environment variables based on `LLM_PROVIDER`.
pub fn from_env() -> Result<Box<dyn LlmClient>, LlmError> {
    let provider = std::env::var("LLM_PROVIDER").unwrap_or_else(|_| "openai".into());
    match Provider::parse(&provider).unwrap_or(Provider::OpenAi) {
        Provider::OpenAi => Ok(Box::new(OpenAiClient::from_env()?)),
        Provider::Anthropic => Ok(Box::new(AnthropicClient::from_env()?)),
        Provider::Gemini => Ok(Box::new(GeminiClient::from_env()?)),
    }
}

#[cfg(test)]
mod tests {
    use super::{Message, Provider, Role};

    #[test]
    fn provider_parsing_accepts_aliases() {
        assert_eq!(Provider::parse("openai"), Some(Provider::OpenAi));
        assert_eq!(Provider::parse("GPT-5"), Some(Provider::OpenAi));
        assert_eq!(Provider::parse("claude"), Some(Provider::Anthropic));
        assert_eq!(Provider::parse(" Gemini "), Some(Provider::Gemini));
        assert_eq!(Provider::parse("mistral"), None);
    }

    #[test]
    fn message_constructors_set_roles() {
        assert_eq!(Message::system("a").role, Role::System);
        assert_eq!(Message::user("b").role, Role::User);
        assert_eq!(Message::assistant("c").role, Role::Assistant);
    }
}
