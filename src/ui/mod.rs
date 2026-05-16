pub mod components;
pub mod event;
pub mod handler;
pub mod icons;
pub mod tui;
pub mod text_utils;
pub mod tool_permissions;

pub use components::{ChatArea, Header, InputArea, LayoutManager, StatusBar, View};
pub use handler::{event_handler::EventHandler, terminal_manager::TerminalManager};
pub use text_utils::{strip_thinking_blocks, preprocess_llm_output};
pub use tui::Tui;
pub use tool_permissions::ToolPermissions;
