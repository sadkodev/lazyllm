#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentMode { #[default] None, Plan, Build, Explore }

impl AgentMode {
    pub fn allowed_tools(&self) -> Option<Vec<&'static str>> {
        match self {
            AgentMode::None => Some(vec![]),
            AgentMode::Plan => Some(vec!["shell_command", "read_file", "research"]),
            AgentMode::Build => Some(vec!["shell_command", "read_file", "write_file", "replace_in_file", "nvim_read_file", "insert_lines", "replace_lines", "vim_command", "diagnostics"]),
            AgentMode::Explore => Some(vec!["shell_command", "read_file", "research", "nvim_read_file", "diagnostics"]),
        }
    }
    pub fn session_type(&self) -> &'static str { match self { AgentMode::None => "chat", _ => "coding" } }
    pub fn is_chat(&self) -> bool { matches!(self, AgentMode::None) }
}
