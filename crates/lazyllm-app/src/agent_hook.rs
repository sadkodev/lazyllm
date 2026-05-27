use lazyllm_core::llm::{LlmMessage, NativeToolCall};
use lazyllm_core::security::RiskLevel;
use serde_json::Value;

use crate::agent_loop::AgentLoopResult;

/// Action a hook can return for lifecycle control
#[derive(Debug, Clone)]
pub enum HookAction {
    Continue,
    Terminate { reason: String },
}

/// Action for text chunk hooks
#[derive(Debug, Clone)]
pub enum ChunkHookAction {
    Continue,
    Suppress,
    Replace(String),
}

/// Action for tool call hooks
#[derive(Debug, Clone)]
pub enum ToolHookAction {
    Continue,
    Skip { reason: String },
    Deny { reason: String },
}

/// Action for tool result hooks
#[derive(Debug, Clone)]
pub enum ResultHookAction {
    Continue,
    Suppress,
    Modify(String),
}

/// Hook trait for observing and controlling the agent loop lifecycle.
/// Every method has a default implementation that returns Continue.
pub trait AgentHook: Send + Sync {
    /// Called at the start of each iteration.
    fn on_start_iteration(
        &self,
        _iteration: usize,
        _accumulated_text: &str,
        _pending_tool_calls: &[NativeToolCall],
    ) -> HookAction {
        HookAction::Continue
    }

    /// Called for each text delta chunk from the LLM stream.
    fn on_text_chunk(
        &self,
        _delta: &str,
        _accumulated: &str,
    ) -> ChunkHookAction {
        ChunkHookAction::Continue
    }

    /// Called before executing each tool call.
    fn on_tool_call(
        &self,
        _name: &str,
        _args: &Value,
        _risk: RiskLevel,
    ) -> ToolHookAction {
        ToolHookAction::Continue
    }

    /// Called after a tool execution completes.
    fn on_tool_result(
        &self,
        _name: &str,
        _content: &str,
        _is_error: bool,
        _duration_ms: u64,
    ) -> ResultHookAction {
        ResultHookAction::Continue
    }

    /// Called when the agent loop completes (success or error).
    fn on_loop_complete(
        &self,
        _result: &AgentLoopResult,
    ) -> HookAction {
        HookAction::Continue
    }
}
