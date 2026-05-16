use crate::domain::security::RiskLevel;

#[derive(Debug)]
pub struct PermissionResponse {
    pub allowed: bool,
    pub remember: bool,
}

pub enum AppEvent {
    Input(crossterm::event::KeyEvent),
    Paste(String),
    Mouse(crossterm::event::MouseEvent),
    LlmResponseChunk(String),
    LlmResponseEnd {
        input_tokens: u32,
        output_tokens: u32,
    },
    StopSignal,
    SendMessage(String),
    OpenModelPicker,
    OpenSessions,
    NewSession,
    DeleteSession,
    ParallelActionRequest {
        command: String,
        context: String,
    },
    ParallelActionUpdate(String),
    ParallelActionEnd,
    OpenShellPopup(Option<String>),
    ConfirmToolAction {
        tool_name: String,
        input: String,
    },
    ToolActionConfirmed,
    RequestToolPermission {
        tool_name: String,
        args_preview: String,
        risk_level: RiskLevel,
        response_tx: tokio::sync::oneshot::Sender<PermissionResponse>,
    },
    ModelsLoaded(Vec<crate::application::ports::llm_provider::ModelInfo>),
    SetToolActive(bool),
    ToolError {
        tool_name: String,
        message: String,
        elapsed: f64,
    },
    AgentLoopToolResult {
        tool_name: String,
        output: String,
        is_error: bool,
    },
    AgentChanged(Option<String>),
    AgentModeChanged(crate::ui::components::AgentMode),
    AgentPipelineStarted { name: String, steps: Vec<String> },
    AgentPipelineStep { step: usize, total: usize, name: String },
    AgentPipelineEnded,
    Error(String),
    Tick,
    Quit,
    ShowHelp,
    ClearChat,
    OpenSearch,
    OpenActionMenu,
    OpenShortcutEditor,
    LspContext { command: String, args: String },
    GitContext { command: String, args: String },
    DebugContext { command: String, args: String },
    EditorEvent(crate::domain::editor::EditorEvent),
    StartWatchMode,
    StopWatchMode,
    ShortcutRebound {
        mode: crate::domain::config::ShortcutMode,
        action: crate::domain::shortcut::ShortcutAction,
        binding: String,
    },
}
