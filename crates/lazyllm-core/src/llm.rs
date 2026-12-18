use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmMessage {
    pub role: crate::message::MessageRole,
    pub content: String,
    pub tool_call_id: Option<String>,
    pub tool_name: Option<String>,
    #[serde(default)]
    pub tool_calls: Option<Vec<NativeToolCall>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NativeToolCall {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub arguments: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmRequest {
    pub messages: Vec<LlmMessage>,
    pub max_tokens: u32,
    pub temperature: f32,
    pub tools: Option<Vec<ToolDefinition>>,
    pub tool_choice: Option<String>,
    pub thinking: bool,
}

impl Default for LlmRequest {
    fn default() -> Self {
        Self {
            messages: Vec::new(),
            max_tokens: 4096,
            temperature: 0.7,
            tools: None,
            tool_choice: None,
            thinking: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LlmResponse {
    pub content: String,
    pub tool_calls: Option<Vec<ToolCall>>,
    pub usage: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default)]
pub struct StreamChunk {
    pub content: String,
    pub tool_calls: Vec<NativeToolCall>,
    pub is_final: bool,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    /// Reasoning text from the model's thinking channel (not part of the answer).
    pub thinking: String,
    /// Why generation stopped, on the final chunk: "stop", "length", ...
    pub finish_reason: Option<String>,
    /// Prompt tokens the provider served from its cache, when it reports
    /// them (Gemini `cachedContentTokenCount`, OpenAI `cached_tokens`, ...).
    pub cached_tokens: Option<u64>,
    /// Time the runtime spent processing the prompt (Ollama
    /// `prompt_eval_duration`). Ollama counts cached tokens as evaluated, so
    /// this is what shows a cache hit there: milliseconds instead of seconds.
    pub prompt_ms: Option<u64>,
}

impl StreamChunk {
    pub fn content(text: impl Into<String>) -> Self {
        Self {
            content: text.into(),
            tool_calls: Vec::new(),
            is_final: false,
            input_tokens: None,
            output_tokens: None,
            ..Default::default()
        }
    }

    #[must_use]
    pub fn final_chunk(input_tokens: Option<u64>, output_tokens: Option<u64>) -> Self {
        Self {
            content: String::new(),
            tool_calls: Vec::new(),
            is_final: true,
            input_tokens,
            output_tokens,
            ..Default::default()
        }
    }
}

#[derive(thiserror::Error, Debug)]
pub enum LlmError {
    #[error("Transport error: {0}")]
    Transport(String),

    #[error("Failed to parse LLM response: {0}")]
    Parse(String),

    #[error("Provider error: {0}")]
    Provider(String),

    #[error("Invalid request: {0}")]
    InvalidRequest(String),

    #[error("Transient error (retryable): {0}")]
    Transient(String),

    #[error("Rate limited (429): {0}")]
    RateLimited(String),

    #[error("Request timeout")]
    Timeout,

    #[error("Context exhausted: used {0}/{1} tokens")]
    ContextExhausted(u64, u64),
}

impl LlmError {
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::Transient(_) | Self::RateLimited(_) | Self::Timeout)
    }
    #[must_use]
    pub fn is_fatal(&self) -> bool {
        !self.is_retryable()
    }
}
