#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentMode { #[default] None, Plan, Build, Explore }

impl AgentMode {
    #[must_use]
    pub fn allowed_tools(&self) -> Option<Vec<&'static str>> {
        match self {
            AgentMode::None => Some(vec![]),
            AgentMode::Plan => Some(vec!["shell_command", "read_file", "research", "skill", "tasks"]),
            AgentMode::Build => Some(vec!["shell_command", "read_file", "write_file", "replace_in_file", "skill", "tasks"]),
            AgentMode::Explore => Some(vec!["shell_command", "read_file", "research", "skill", "tasks"]),
        }
    }
    #[must_use]
    pub fn session_type(&self) -> &'static str { match self { AgentMode::None => "chat", _ => "coding" } }
    #[must_use]
    pub fn is_chat(&self) -> bool { matches!(self, AgentMode::None) }
    /// Modes that must not change the workspace. Shell commands are limited
    /// to read-only ones (see `shell_effect::is_read_only_command`).
    #[must_use]
    pub fn is_read_only(&self) -> bool { matches!(self, AgentMode::Plan | AgentMode::Explore) }
}
