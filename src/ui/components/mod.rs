#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TuiMode {
    #[default]
    Normal,
    Insert,
    Visual,
    Command,
    Watch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentMode {
    #[default]
    None,
    Plan,
    Build,
    Explore,
}

impl AgentMode {
    pub fn allowed_tools(&self) -> Option<Vec<&'static str>> {
        match self {
            AgentMode::None => Some(vec![]),
            AgentMode::Plan => Some(vec![
                "shell_command",
                "read_file",
                "background_research",
            ]),
            AgentMode::Build => Some(vec![
                "shell_command",
                "read_file",
                "file_write",
                "file_replace",
                "nvim_read_file",
                "nvim_insert",
                "nvim_replace_lines",
                "nvim_exec_command",
                "nvim_get_diagnostics",
            ]),
            AgentMode::Explore => Some(vec![
                "shell_command",
                "read_file",
                "background_research",
                "nvim_read_file",
                "nvim_get_diagnostics",
            ]),
        }
    }

    pub fn session_type(&self) -> &'static str {
        match self {
            AgentMode::None => "chat",
            _ => "coding",
        }
    }

    pub fn is_chat(&self) -> bool {
        matches!(self, AgentMode::None)
    }
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub enum View {
    Normal,
    Help,
    Settings,
    WithPopup(String),
    Secondary(String, String),
    SessionList,
    Watch,
    Shell(String),
    ConfirmAction(String),
    PermissionPrompt,
    ShortcutEditor,
}

use ratatui::layout::{Constraint, Direction, Layout, Rect};

pub fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}

pub mod theme_tokens;
pub mod action_menu;
pub mod agent_status;
pub mod bar;
pub mod chat;
pub mod footer_hint;
pub mod header;
pub mod input;
pub mod layout;
pub mod markdown;
pub mod model_picker;
pub mod permission_bar;
pub mod session_picker;
pub mod shortcut_picker;
pub mod thinking_bar;
pub mod widget_cell;

// Re-export theme tokens as flat constants for backward compatibility
pub use theme_tokens::*;

pub use action_menu::{ActionItem, ActionMenu};
pub use agent_status::AgentStatus;
pub use bar::StatusBar;
pub use chat::ChatArea;
pub use header::Header;
pub use input::InputArea;
pub use layout::LayoutManager;
pub use markdown::MarkdownRenderer;
pub use model_picker::ModelPicker;
pub use permission_bar::PermissionBar;
pub use session_picker::SessionPicker;
pub use shortcut_picker::ShortcutPicker;
pub use thinking_bar::ThinkingBar;
