use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;

/// Metadata parsed from YAML frontmatter of an agent .md file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentMetadata {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default = "default_timeout_multiplier")]
    pub timeout_multiplier: u8,
    #[serde(default)]
    pub auto_approve: bool,
}

fn default_timeout_multiplier() -> u8 {
    1
}

/// A sub-agent with its parsed metadata and prompt template (body after frontmatter).
#[derive(Debug, Clone)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub description: String,
    pub prompt_template: String,
    pub tools: Vec<String>,
    pub timeout_multiplier: u8,
    pub auto_approve: bool,
}

impl Agent {
    /// Render the agent's prompt template for injection into a system prompt.
    /// Replaces `{tools_list}` with the agent's authorized tools.
    #[must_use]
    pub fn render_prompt(&self) -> String {
        let tools_str = self.tools.join(", ");
        self.prompt_template
            .replace("{tools_list}", &tools_str)
            .replace("{agent_name}", &self.name)
            .replace("{agent_description}", &self.description)
    }
}

#[derive(Debug, Clone)]
pub struct AgentError(pub String);

impl fmt::Display for AgentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Agent error: {}", self.0)
    }
}

impl std::error::Error for AgentError {}

impl From<serde_yml::Error> for AgentError {
    fn from(e: serde_yml::Error) -> Self {
        AgentError(format!("YAML parse error: {e}"))
    }
}

impl From<std::io::Error> for AgentError {
    fn from(e: std::io::Error) -> Self {
        AgentError(format!("IO error: {e}"))
    }
}

/// In-memory registry of all discovered agents.
pub struct AgentRegistry {
    agents: HashMap<String, Agent>,
}

impl AgentRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            agents: HashMap::new(),
        }
    }

    pub fn load_all(agents_dir: &std::path::Path) -> Result<Self, AgentError> {
        let mut registry = AgentRegistry::new();

        if !agents_dir.exists() {
            return Ok(registry);
        }

        for entry in std::fs::read_dir(agents_dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("md")
                && let Some(filename) = path.file_stem().and_then(|s| s.to_str()) {
                    let content = std::fs::read_to_string(&path)?;
                    match Self::parse_agent_file(&content, filename) {
                        Ok(agent) => {
                            registry.agents.insert(agent.id.clone(), agent);
                        }
                        Err(e) => {
                            tracing::warn!("Failed to parse agent file {:?}: {}", path, e);
                        }
                    }
                }
        }

        Ok(registry)
    }

    /// Parse a single .md file with optional YAML frontmatter.
    fn parse_agent_file(content: &str, filename: &str) -> Result<Agent, AgentError> {
        // Try to find frontmatter: --- (open) ... --- (close) then body
        let trimmed = content.trim_start();
        if let Some(body_start) = trimmed.strip_prefix("---") {
            // Find closing ---
            if let Some(closed) = body_start.find("\n---") {
                let frontmatter = &body_start[..closed].trim();
                let body = &body_start[closed + 4..].trim_start();
                let meta: AgentMetadata = serde_yml::from_str(frontmatter)?;
                // Derive id from filename if not set in frontmatter
                let id = if meta.id.is_empty() {
                    filename.to_string()
                } else {
                    meta.id
                };
                return Ok(Agent {
                    id: id.clone(),
                    name: if meta.name.is_empty() { id } else { meta.name },
                    description: meta.description,
                    prompt_template: body.to_string(),
                    tools: meta.tools,
                    timeout_multiplier: meta.timeout_multiplier,
                    auto_approve: meta.auto_approve,
                });
            }
        }

        // No frontmatter — treat whole file as prompt, derive id from filename
        Ok(Agent {
            id: filename.to_string(),
            name: filename.to_string(),
            description: String::new(),
            prompt_template: trimmed.to_string(),
            tools: Vec::new(),
            timeout_multiplier: 1,
            auto_approve: false,
        })
    }

    #[must_use]
    pub fn find(&self, id: &str) -> Option<&Agent> {
        self.agents.get(id)
    }

    #[must_use]
    pub fn list(&self) -> Vec<&Agent> {
        self.agents.values().collect()
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.agents.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.agents.is_empty()
    }

    /// Render a manifest list of all agents for prompt injection (e.g., Router).
    #[must_use]
    pub fn render_agents_prompt(&self) -> String {
        if self.agents.is_empty() {
            return String::new();
        }
        let mut lines = vec!["## AVAILABLE AGENTS".to_string()];
        for agent in self.agents.values() {
            lines.push(format!(
                "- {} ({}): {} — tools: [{}]",
                agent.id,
                agent.name,
                agent.description,
                agent.tools.join(", ")
            ));
        }
        lines.join("\n")
    }
}

impl Default for AgentRegistry {
    fn default() -> Self {
        Self::new()
    }
}

