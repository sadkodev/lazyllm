/// Modes of input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    Visual,
    Command,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum View {
    Normal,
    Help,
    Settings,
    WithPopup(String),
    Visual,
}

pub mod bar;
pub mod chat;
pub mod header;
pub mod input;
pub mod layout;

pub use bar::StatusBar;
pub use chat::ChatArea;
pub use header::Header;
pub use input::InputArea;
pub use layout::LayoutManager;
