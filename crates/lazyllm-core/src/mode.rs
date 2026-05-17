#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentMode { #[default] None, Plan, Build, Explore }

impl AgentMode {
    pub fn allowed_tools(&self) -> Option<Vec<&'static str>> {
        match self {
            AgentMode::None => Some(vec![]),
            AgentMode::Plan => Some(vec!["shell_command", "read_file", "background_research"]),
            AgentMode::Build => Some(vec!["shell_command", "read_file", "file_write", "file_replace", "nvim_read_file", "nvim_insert", "nvim_replace_lines", "nvim_exec_command", "nvim_get_diagnostics"]),
            AgentMode::Explore => Some(vec!["shell_command", "read_file", "background_research", "nvim_read_file", "nvim_get_diagnostics"]),
        }
    }
    pub fn session_type(&self) -> &'static str { match self { AgentMode::None => "chat", _ => "coding" } }
    pub fn is_chat(&self) -> bool { matches!(self, AgentMode::None) }
}
