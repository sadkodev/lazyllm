#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    Visual,
    Command,
    Watch,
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
    ShortcutEditor,
}


use ratatui::layout::{Constraint, Direction, Layout, Rect};

/// Helper to create a centered rect for popups/overlays.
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


use ratatui::style::Color;

/// Shared color tokens for consistent styling across components.
pub const EMULATOR_BG: Color = Color::Rgb(2, 4, 8);
pub const SELECTION_BG: Color = Color::Rgb(30, 40, 70);
pub const BORDER_COLOR: Color = Color::Rgb(40, 40, 40);
pub const POPUP_BORDER: Color = Color::Rgb(60, 75, 95);

pub mod widget_cell;
pub mod footer_hint;
pub mod action_menu;
pub mod bar;
pub mod chat;
pub mod header;
pub mod input;
pub mod layout;
pub mod markdown;
pub mod model_picker;
pub mod session_picker;
pub mod shortcut_picker;
pub mod thinking_bar;

pub use action_menu::{ActionItem, ActionMenu};
pub use bar::StatusBar;
pub use chat::ChatArea;
pub use header::Header;
pub use input::InputArea;
pub use layout::LayoutManager;
pub use markdown::MarkdownRenderer;
pub use model_picker::ModelPicker;
pub use session_picker::SessionPicker;
pub use shortcut_picker::ShortcutPicker;
pub use thinking_bar::ThinkingBar;
