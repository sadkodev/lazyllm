use serde::{Deserialize, Serialize};
use crate::security::RiskLevel;
use crate::mode::AgentMode;
use crate::config::ShortcutMode;
use crate::shortcut::ShortcutAction;
use crate::editor::EditorEvent;

#[derive(Debug)]
pub struct PermissionResponse { pub allowed: bool, pub remember: bool }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo { pub name: String, pub context_length: Option<usize> }

#[derive(Debug, Clone)]
pub struct McpServerItem {
    pub name: String,
    pub transport: String,
    pub url: String,
    pub connected: bool,
    pub tool_count: usize,
}

/// What the agent harness is doing, for the activity panel (`T`).
/// Informational only: nothing depends on these to work.
#[derive(Debug, Clone, PartialEq)]
pub enum AgentActivity {
    /// A model call was sent.
    ModelCall {
        iteration: usize,
        messages: usize,
        tools: usize,
        thinking: bool,
        /// Share of the request identical to the previous one (what the
        /// runtime can serve from its KV cache), when known.
        reuse: Option<crate::prompt_reuse::PromptReuse>,
    },
    /// The model finished a call.
    ModelDone {
        iteration: usize,
        finish_reason: Option<String>,
        content_chars: usize,
        thinking_chars: usize,
        tool_calls: usize,
        /// Prompt size the provider reported, the part it served from its
        /// cache (when reported) and the time it spent on the prompt.
        prompt_tokens: Option<u64>,
        cached_tokens: Option<u64>,
        prompt_ms: Option<u64>,
    },
    /// The model asked for these tools: (name, short argument preview).
    ToolCalls(Vec<(String, String)>),
    /// The text streamed by the current model call was rejected by the
    /// harness (the call is retried): the UI must drop it.
    Retract(String),
    /// Anything else worth knowing: retries, guards, cancellation.
    Note(String),
}

#[allow(dead_code)]
pub enum AppEvent {
    Input(crossterm::event::KeyEvent),
    Paste(String),
    Mouse(crossterm::event::MouseEvent),
    LlmResponseChunk(String),
    /// Reasoning text streamed on the model's thinking channel (not part of the answer).
    LlmThinkingChunk(String),
    /// Progress of the agent harness (model calls, tool calls, retries).
    AgentActivity(AgentActivity),
    LlmResponseEnd { input_tokens: u32, output_tokens: u32 },
    StopSignal,
    SendMessage(String),
    OpenModelPicker,
    OpenSessions,
    NewSession,
    DeleteSession,
    ParallelActionRequest { command: String, context: String },
    ParallelActionUpdate(String),
    ParallelActionEnd,
    OpenShellPopup(Option<String>),
    ConfirmToolAction { tool_name: String, input: String },
    ToolActionConfirmed,
    RequestToolPermission { tool_name: String, args_preview: String, risk_level: RiskLevel, response_tx: tokio::sync::oneshot::Sender<PermissionResponse> },
    ModelsLoaded(Vec<ModelInfo>),
    SetToolActive(bool),
    ToolError { tool_name: String, message: String, elapsed: f64 },
    AgentLoopToolResult { tool_name: String, output: String, is_error: bool, duration_ms: u64, diff: Option<String> },
    AgentChanged(Option<String>),
    AgentModeChanged(AgentMode),
    AgentPipelineStarted { name: String, steps: Vec<String> },
    AgentPipelineStep { step: usize, total: usize, name: String },
    AgentPipelineEnded,
    Error(String),
    Tick,
    OpenMcpList(Vec<McpServerItem>),
    SkillsLoaded(Vec<crate::skill::SkillInfo>),
    Quit,
    ShowHelp,
    ClearChat,
    OpenSearch,
    OpenActionMenu,
    OpenShortcutEditor,
    LspContext { command: String, args: String },
    GitContext { command: String, args: String },
    DebugContext { command: String, args: String },
    EditorEvent(EditorEvent),
    StartWatchMode,
    StopWatchMode,
    ShortcutRebound { mode: ShortcutMode, action: ShortcutAction, binding: String },
}
