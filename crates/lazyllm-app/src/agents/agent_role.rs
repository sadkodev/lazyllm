use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Defines the context and permissions of an agent
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentRole {
    pub id: String,
    pub name: String,
    pub system_prompt: String,
    pub allowed_tools: Vec<String>,
    pub max_depth: u32,
    pub model: Option<String>,
}

/// Output produced by any agent after execution
#[derive(Debug, Clone)]
pub struct AgentOutput {
    pub success: bool,
    pub content: String,
    pub tool_results: Vec<(String, lazyllm_core::tool::ToolResult)>,
    pub context_updates: HashMap<String, String>,
}

/// A configured pipeline of agent roles
#[derive(Debug, Clone)]
pub struct AgentPipeline {
    pub name: String,
    pub steps: Vec<AgentRole>,
}

impl AgentRole {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            system_prompt: String::new(),
            allowed_tools: Vec::new(),
            max_depth: 5,
            model: None,
        }
    }

    pub fn with_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.system_prompt = prompt.into();
        self
    }

    #[must_use]
    pub fn with_tools(mut self, tools: Vec<String>) -> Self {
        self.allowed_tools = tools;
        self
    }

    #[must_use]
    pub fn with_max_depth(mut self, depth: u32) -> Self {
        self.max_depth = depth;
        self
    }
}

impl AgentPipeline {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            steps: Vec::new(),
        }
    }

    #[must_use]
    pub fn add_step(mut self, role: AgentRole) -> Self {
        self.steps.push(role);
        self
    }
}
