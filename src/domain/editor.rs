use serde::{Deserialize, Serialize};

/// Position in a Neovim buffer (1-indexed for display)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EditorPosition {
    pub file: String,       // absolute path
    pub line: usize,        // 1-indexed
    pub column: usize,      // 1-indexed
    pub buffer_nr: u32,     // nvim buffer handle
}

/// Events sent FROM Neovim TO the Rust agent
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EditorEvent {
    CursorMoved {
        position: EditorPosition,
        timestamp: u64,
    },
    TextChanged {
        file: String,
        buffer_nr: u32,
        dirty: bool,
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
    /// Replace lines in a buffer. start/end are 0-indexed in nvim API
    ReplaceLines {
        buffer_nr: u32,
        start_line: usize,
        end_line: usize,
        new_lines: Vec<String>,
    },
    /// Insert text at a specific cursor position
    InsertAt {
        buffer_nr: u32,
        line: usize,
        column: usize,
        text: String,
    },
    /// Release write lock for a file
    ReleaseLock {
        file: String,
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
}
