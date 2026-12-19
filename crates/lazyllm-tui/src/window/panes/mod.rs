//! The concrete windows.

pub mod actions;
pub mod activity;
pub mod changes;
pub mod text;

pub use actions::{ActionLog, ActionsPane};
pub use changes::ChangesPane;
pub use activity::ActivityPane;
pub use text::TextPane;
