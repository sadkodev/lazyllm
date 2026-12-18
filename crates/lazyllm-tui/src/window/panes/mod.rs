//! The concrete windows.

pub mod actions;
pub mod activity;
pub mod text;

pub use actions::{ActionsPane, record_tool_result};
pub use activity::ActivityPane;
pub use text::TextPane;
