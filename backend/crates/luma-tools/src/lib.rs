//! Tool abstraction for agent actions (calendar, CRM, email, webhooks, KB/RAG).
//!
//! Tools are intentionally schema-driven (JSON in/out) so the LLM layer can
//! expose them as function calls in a later phase without changing this surface.

pub mod web;

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolInput {
    pub args: serde_json::Value,
}

impl ToolInput {
    pub fn new(args: serde_json::Value) -> Self {
        Self { args }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolOutput {
    pub result: serde_json::Value,
}

impl ToolOutput {
    pub fn new(result: serde_json::Value) -> Self {
        Self { result }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("tool not found: {0}")]
    NotFound(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("execution failed: {0}")]
    Execution(String),
    #[error("not implemented: {0}")]
    NotImplemented(&'static str),
}

#[async_trait]
pub trait Tool: Send + Sync {
    /// Stable identifier used by the LLM to invoke the tool.
    fn name(&self) -> &str;

    /// Human/LLM-facing description.
    fn description(&self) -> &str;

    /// JSON Schema describing the expected `ToolInput::args`.
    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({ "type": "object" })
    }

    async fn execute(&self, input: ToolInput) -> Result<ToolOutput, ToolError>;
}

/// Registry of available tools, keyed by name.
#[derive(Clone, Default)]
pub struct ToolRegistry {
    tools: HashMap<String, Arc<dyn Tool>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, tool: Arc<dyn Tool>) {
        self.tools.insert(tool.name().to_string(), tool);
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.get(name).cloned()
    }

    pub fn names(&self) -> Vec<String> {
        self.tools.keys().cloned().collect()
    }

    pub async fn execute(&self, name: &str, input: ToolInput) -> Result<ToolOutput, ToolError> {
        let tool = self
            .get(name)
            .ok_or_else(|| ToolError::NotFound(name.to_string()))?;
        tool.execute(input).await
    }
}

/// Example built-in tool: returns the current UTC time. Serves as a template
/// for future Calendar/CRM/Email/Webhook/Knowledge-Base/RAG tools.
pub struct EchoTool;

#[async_trait]
impl Tool for EchoTool {
    fn name(&self) -> &str {
        "echo"
    }
    fn description(&self) -> &str {
        "Echoes the provided arguments back. Placeholder/template tool."
    }
    async fn execute(&self, input: ToolInput) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::new(input.args))
    }
}

#[cfg(test)]
mod tests {
    use super::{EchoTool, ToolRegistry};
    use std::sync::Arc;

    #[test]
    fn registry_tracks_registered_tools() {
        let mut reg = ToolRegistry::new();
        assert!(reg.get("echo").is_none());
        reg.register(Arc::new(EchoTool));
        assert!(reg.get("echo").is_some());
        assert_eq!(reg.names(), vec!["echo".to_string()]);
    }
}
