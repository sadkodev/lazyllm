use serde::{Deserialize, Serialize};

/// Position in a Neovim buffer (1-indexed for display)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EditorPosition {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub buffer_nr: u32,
}

/// A classified text change detected by the Lua diff engine
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextChange {
    pub kind: String,
    pub start_line: usize,
    pub end_line: usize,
    pub description: String,
}

/// Events sent FROM Neovim TO the Rust agent
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EditorEvent {
    /// First message after connection: handshake with project directory
    Handshake { cwd: String },
    CursorMoved {
        position: EditorPosition,
        timestamp: u64,
    },
    TextChanged {
        file: String,
        buffer_nr: u32,
        dirty: bool,
        /// Classified diff of the change (computed by Lua)
        #[serde(default)]
        changes: Vec<TextChange>,
        /// Snapshot of the buffer lines (optional, for deep diff)
        #[serde(default)]
        lines: Vec<String>,
    },
    CursorHold {
        position: EditorPosition,
        timestamp: u64,
    },
    BufWritePost {
        file: String,
        buffer_nr: u32,
    },
    BufEnter {
        file: String,
        buffer_nr: u32,
    },
}

/// Commands sent FROM Rust agent TO Neovim
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentCommand {
    /// Response to handshake: does the project match?
    HandshakeResult {
        accepted: bool,
        our_cwd: String,
    },
    ReplaceLines {
        buffer_nr: u32,
        start_line: usize,
        end_line: usize,
        new_lines: Vec<String>,
    },
    InsertAt {
        buffer_nr: u32,
        line: usize,
        column: usize,
        text: String,
    },
    ReleaseLock {
        file: String,
    },
    /// Execute an arbitrary Neovim command
    ExecCommand {
        command: String,
    },
    /// Get lines from a buffer
    GetLines {
        buffer_nr: u32,
        start_line: usize,
        end_line: usize,
    },
}

/// Responses FROM Neovim TO Rust agent (acknowledge commands)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentResponse {
    Applied {
        buffer_nr: u32,
        lines_changed: usize,
    },
    Error {
        message: String,
    },
    /// Lines returned from `GetLines` command
    Lines {
        lines: Vec<String>,
    },
    /// Generic command output
    CommandOutput {
        output: String,
    },
}


#[async_trait::async_trait]
pub trait EditorClient: Send + Sync {
    async fn current_position(&self) -> Option<EditorPosition>;
    async fn wait_for_idle(&self, file: std::path::PathBuf);
}
