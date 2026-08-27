use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

use lazyllm_core::llm::ToolDefinition;
use lazyllm_core::security::RiskLevel;
use crate::tool_trait::{Tool, ToolResult};

/// Shared mutable state behind a `ToolServerHandle`.
struct ToolServerState {
    tools: HashMap<String, Arc<dyn Tool>>,
    static_names: Vec<String>,
}

impl ToolServerState {
    fn new() -> Self {
        Self { tools: HashMap::new(), static_names: Vec::new() }
    }
}

/// Builder for constructing a shared `ToolServerHandle`.
pub struct ToolServer {
    state: ToolServerState,
}

impl ToolServer {
    #[must_use]
    pub fn new() -> Self {
        Self { state: ToolServerState::new() }
    }

    pub fn add_tool(mut self, tool: Arc<dyn Tool>) -> Self {
        let name = tool.name().to_string();
        self.state.static_names.push(name.clone());
        self.state.tools.insert(name, tool);
        self
    }

    #[must_use]
    pub fn add_tools(mut self, tools: Vec<Arc<dyn Tool>>) -> Self {
        for tool in tools {
            let name = tool.name().to_string();
            self.state.static_names.push(name.clone());
            self.state.tools.insert(name, tool);
        }
        self
    }

    #[must_use]
    pub fn run(self) -> ToolServerHandle {
        ToolServerHandle(Arc::new(RwLock::new(self.state)))
    }
}

impl Default for ToolServer {
    fn default() -> Self { Self::new() }
}

/// Cheaply-cloneable handle to the shared tool server state.
/// All operations acquire locks on the underlying `RwLock`.
/// Multiple handles can share the same tool state.
///
/// Inspired by Rig's `ToolServerHandle` pattern.
#[derive(Clone)]
pub struct ToolServerHandle(Arc<RwLock<ToolServerState>>);

impl ToolServerHandle {
    #[must_use]
    pub fn empty() -> Self {
        ToolServer::new().run()
    }

    /// Add a tool at runtime (write lock).
    pub async fn add_tool(&self, tool: Arc<dyn Tool>) {
        let name = tool.name().to_string();
        let mut state = self.0.write().await;
        state.static_names.push(name.clone());
        state.tools.insert(name, tool);
    }

    /// Remove a tool by name (write lock).
    pub async fn remove_tool(&self, name: &str) {
        let mut state = self.0.write().await;
        state.static_names.retain(|n| n != name);
        state.tools.remove(name);
    }

    /// Look up a tool by name (read lock).
    pub async fn find_tool(&self, name: &str) -> Option<Arc<dyn Tool>> {
        let state = self.0.read().await;
        state.tools.get(name).cloned()
    }

    /// Get tool risk level for permission checks.
    pub async fn tool_risk(&self, name: &str) -> RiskLevel {
        let state = self.0.read().await;
        state.tools.get(name)
            .map_or(RiskLevel::High, |t| t.risk_level())
    }

    /// Call a tool by name with JSON args — clone-under-read-lock pattern.
    /// The tool handle is cloned under a brief read lock so that
    /// long-running tool executions never block writers.
    pub async fn call_tool(&self, name: &str, input: serde_json::Value, root_path: &std::path::Path) -> Option<ToolResult> {
        let tool = {
            let state = self.0.read().await;
            state.tools.get(name).cloned()
        };

        if let Some(tool) = tool {
            Some(tool.execute(input, root_path).await)
        } else {
            None
        }
    }

    /// Get tool definitions for all registered tools.
    pub async fn tool_definitions(&self) -> Vec<ToolDefinition> {
        let state = self.0.read().await;
        state.static_names.iter()
            .filter_map(|name| state.tools.get(name))
            .map(|t| ToolDefinition {
                name: t.name().to_string(),
                description: t.description().to_string(),
                parameters: t.input_schema(),
            })
            .collect()
    }

    /// Get tool definitions filtered by allowed tool names.
    pub async fn filtered_definitions(&self, allowed: Option<&[String]>) -> Vec<ToolDefinition> {
        let defs = self.tool_definitions().await;
        match allowed {
            Some(names) => defs.into_iter().filter(|d| names.contains(&d.name)).collect(),
            None => defs,
        }
    }

    /// Return count of registered tools.
    pub async fn tool_count(&self) -> usize {
        let state = self.0.read().await;
        state.tools.len()
    }

    /// Return all tool names.
    pub async fn tool_names(&self) -> Vec<String> {
        let state = self.0.read().await;
        state.tools.keys().cloned().collect()
    }
}
