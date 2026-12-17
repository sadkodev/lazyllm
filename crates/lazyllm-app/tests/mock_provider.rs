//! Mock `LlmProvider` for integration tests.
//!
//! Returns pre-programmed `StreamChunk` sequences to simulate LLM responses
//! without requiring a real model or network connection.

use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use async_trait::async_trait;
use futures::Stream;
use lazyllm_core::events::ModelInfo;
use lazyllm_core::llm::{LlmError, LlmRequest, StreamChunk};
use lazyllm_llm::provider::{LlmProvider, StatusLLM};
use serde_json::Value;

/// A single pre-programmed LLM response, consisting of a sequence of stream chunks.
pub type MockResponse = Vec<StreamChunk>;

/// Mock provider that returns pre-programmed responses in order.
/// Each call to `generate_response_stream` returns the next response.
/// If responses are exhausted, returns an empty text chunk.
pub struct MockProvider {
    responses: Vec<MockResponse>,
    call_count: AtomicUsize,
    context_limit: usize,
    /// After its chunks, the stream never ends (a stalled provider).
    stall: bool,
    /// Captured requests for inspection in tests.
    pub captured_requests: Mutex<Vec<LlmRequest>>,
}

impl MockProvider {
    #[must_use]
    pub fn new(responses: Vec<MockResponse>) -> Self {
        Self {
            responses,
            call_count: AtomicUsize::new(0),
            context_limit: 32768,
            stall: false,
            captured_requests: Mutex::new(Vec::new()),
        }
    }

    /// Streams stay open forever after their chunks, like a provider that
    /// stops sending mid-answer.
    #[allow(dead_code)]
    pub fn with_stall(mut self) -> Self {
        self.stall = true;
        self
    }

    pub fn with_context_limit(mut self, limit: usize) -> Self {
        self.context_limit = limit;
        self
    }

    pub fn call_count(&self) -> usize {
        self.call_count.load(Ordering::SeqCst)
    }

    pub fn last_request(&self) -> Option<LlmRequest> {
        let guard = self.captured_requests.lock().ok()?;
        guard.last().cloned()
    }
}

#[async_trait]
impl LlmProvider for MockProvider {
    async fn generate_response_stream(
        &self,
        request: &LlmRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<StreamChunk, LlmError>> + Send>>, LlmError> {
        if let Ok(mut guard) = self.captured_requests.lock() {
            guard.push(request.clone());
        }

        let idx = self.call_count.fetch_add(1, Ordering::SeqCst);
        let chunks: Vec<StreamChunk> = if idx < self.responses.len() {
            self.responses[idx].clone()
        } else {
            vec![StreamChunk::content("Done.")]
        };

        let stream = futures::stream::iter(chunks.into_iter().map(Ok));
        if self.stall {
            use futures::StreamExt;
            return Ok(Box::pin(stream.chain(futures::stream::pending())));
        }
        Ok(Box::pin(stream))
    }

    async fn generate_status(&self) -> Result<StatusLLM, LlmError> {
        Ok(StatusLLM::Ready)
    }

    async fn list_models(&self) -> Result<Vec<String>, LlmError> {
        Ok(vec!["mock-model".to_string()])
    }

    async fn list_models_detailed(&self) -> Result<Vec<ModelInfo>, LlmError> {
        Ok(vec![ModelInfo {
            name: "mock-model".to_string(),
            context_length: Some(self.context_limit),
        }])
    }

    fn get_context_limit(&self) -> usize {
        self.context_limit
    }
}

// ---------------------------------------------------------------------------
// Helper functions for building mock responses
// ---------------------------------------------------------------------------

/// Create a text-only stream chunk (no tool calls).
#[must_use]
pub fn text_chunk(content: &str) -> StreamChunk {
    StreamChunk {
        content: content.to_string(),
        tool_calls: Vec::new(),
        is_final: false,
        input_tokens: None,
        output_tokens: None,
        ..Default::default()
    }
}

/// Create a stream chunk with a single tool call.
#[must_use]
pub fn tool_call_chunk(tool_name: &str, args: Value) -> StreamChunk {
    StreamChunk {
        content: String::new(),
        tool_calls: vec![lazyllm_core::llm::NativeToolCall {
                id: None,
            name: tool_name.to_string(),
            arguments: args,
        }],
        is_final: false,
        input_tokens: None,
        output_tokens: None,
        ..Default::default()
    }
}

/// Create a combined chunk with both text and a tool call.
#[must_use]
pub fn text_and_tool_chunk(text: &str, tool_name: &str, args: Value) -> StreamChunk {
    StreamChunk {
        content: text.to_string(),
        tool_calls: vec![lazyllm_core::llm::NativeToolCall {
                id: None,
            name: tool_name.to_string(),
            arguments: args,
        }],
        is_final: false,
        input_tokens: None,
        output_tokens: None,
        ..Default::default()
    }
}

/// Create a final chunk with token counts.
#[must_use]
pub fn final_chunk(input_tokens: u64, output_tokens: u64) -> StreamChunk {
    StreamChunk {
        content: String::new(),
        tool_calls: Vec::new(),
        is_final: true,
        input_tokens: Some(input_tokens),
        output_tokens: Some(output_tokens),
        ..Default::default()
    }
}

/// Build a mock response that includes a tool call followed by a final chunk.
#[must_use]
pub fn response_with_tool(text: &str, tool_name: &str, args: Value) -> MockResponse {
    vec![
        text_and_tool_chunk(text, tool_name, args),
        final_chunk(100, 50),
    ]
}

/// Build a mock response that is text-only (no tool calls) — ends the loop.
#[must_use]
pub fn response_text_only(text: &str) -> MockResponse {
    vec![text_chunk(text), final_chunk(100, 50)]
}

/// Build a mock response that simulates a bash code block (simulation detection).
#[must_use]
pub fn response_simulation(text: &str) -> MockResponse {
    vec![text_chunk(text), final_chunk(100, 50)]
}

/// Build a mock response with several tool calls in one assistant turn
/// (no provider-supplied ids, like Ollama).
#[must_use]
pub fn response_with_tools(calls: Vec<(&str, Value)>) -> MockResponse {
    vec![
        StreamChunk {
            content: String::new(),
            tool_calls: calls
                .into_iter()
                .map(|(name, args)| lazyllm_core::llm::NativeToolCall {
                    id: None,
                    name: name.to_string(),
                    arguments: args,
                })
                .collect(),
            is_final: false,
            input_tokens: None,
            output_tokens: None,
            ..Default::default()
        },
        final_chunk(100, 50),
    ]
}
