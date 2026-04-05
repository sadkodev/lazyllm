use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContextTrigger {
    File,    // @path/to/file or @*.rs
    Command, // /command
    Lsp,     // $symbol
    Tag,     // #tag
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    pub label: String,
    pub description: Option<String>,
    pub trigger: ContextTrigger,
}

pub struct ContextMatch {
    pub trigger: ContextTrigger,
    pub query: String,
    pub range: (usize, usize), // Start and end index in the input string
}
