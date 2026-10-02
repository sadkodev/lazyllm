#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TuiMode { #[default] Normal, Insert, Visual, Command, Watch }
pub use lazyllm_core::mode::AgentMode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum View { Normal, Help, Settings, WithPopup(String), Secondary(String, String), SessionList, Watch, Shell(String), ConfirmAction(String), PermissionPrompt, ShortcutEditor, AgentActionPopup, QuitConfirm }

pub mod action_menu;
pub mod agent_status;
pub mod bar;
pub mod chat;
pub mod file_injection;
pub mod footer_hint;
pub mod header;
pub mod input_buffer;
pub mod input;
pub mod input_render;
pub mod input_keys;
pub mod input_paste;
pub mod input_suggestions;
pub mod layout;
pub mod markdown;
pub mod mcp_picker;
pub mod model_picker;
pub mod permission_bar;
pub mod popup;
pub mod session_picker;
pub mod shortcut_picker;
pub mod theme_tokens;
pub mod thinking_bar;
pub mod widget_cell;

pub use theme_tokens::*;
pub use action_menu::{ActionItem, ActionMenu};
pub use agent_status::AgentStatus;
pub use bar::StatusBar;
pub use chat::ChatArea;
pub use header::Header;
pub use input::InputArea;
pub use layout::LayoutManager;
pub use markdown::MarkdownRenderer;
pub use mcp_picker::McpPicker;
pub use model_picker::ModelPicker;
pub use permission_bar::PermissionBar;
pub use session_picker::SessionPicker;
pub use shortcut_picker::ShortcutPicker;
pub use thinking_bar::ThinkingBar;

use lazyllm_core::config::ShortcutMode;
impl From<&TuiMode> for ShortcutMode {
    fn from(m: &TuiMode) -> Self {
        match m {
            TuiMode::Normal | TuiMode::Watch => ShortcutMode::Normal,
            TuiMode::Insert => ShortcutMode::Insert,
            TuiMode::Visual => ShortcutMode::Visual,
            TuiMode::Command => ShortcutMode::Command,
        }
    }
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
