#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TuiMode { #[default] Normal, Insert, Visual, Command, Watch }
pub use lazyllm_core::mode::AgentMode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum View { Normal, Help, Settings, WithPopup(String), Secondary(String, String), SessionList, Watch, Shell(String), ConfirmAction(String), PermissionPrompt, ShortcutEditor }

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
pub use model_picker::ModelPicker;
pub use permission_bar::PermissionBar;
pub use session_picker::SessionPicker;
pub use shortcut_picker::ShortcutPicker;
pub use thinking_bar::ThinkingBar;
