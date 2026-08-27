//! Tool registry and tool server handle.
//!
//! Wraps `ToolExecutor` (the actual tool dispatch layer) plus the
//! `ToolServerHandle` used to push tool metadata to external subscribers
//! (MCP clients, the watcher, etc.).

use std::path::PathBuf;
use std::sync::Arc;

use lazyllm_core::llm::ToolDefinition;
use lazyllm_tools::tool_executor::ToolExecutor;
use lazyllm_tools::tool_server::ToolServerHandle;
use lazyllm_tools::tool_trait::{Tool, ToolResult};

pub struct ToolRegistry {
    executor: ToolExecutor,
    server: ToolServerHandle,
}

impl ToolRegistry {
    #[must_use]
    pub fn new(root_path: PathBuf) -> Self {
        Self {
            executor: ToolExecutor::new(root_path),
            server: ToolServerHandle::empty(),
        }
    }

    pub fn register_tool(&mut self, tool: Arc<dyn Tool>) {
        self.executor.register_tool(tool.clone());
        // Queue the async add — will complete on next yield point
        // (tokio::spawn is fine here since register_tool is called during init, not hot path)
        let handle = self.server.clone();
        tokio::spawn(async move { handle.add_tool(tool).await });
    }

    #[must_use]
    pub fn tools(&self) -> &Vec<Arc<dyn Tool>> {
        self.executor.tools()
    }

    #[must_use]
    pub fn server(&self) -> &ToolServerHandle {
        &self.server
    }

    /// Borrow the executor. Used by orchestrators (`agent_loop`) that need to
    /// dispatch tool calls directly.
    #[must_use]
    pub fn executor(&self) -> &ToolExecutor {
        &self.executor
    }

    /// Build tool definitions for the LLM tool-calling API.
    #[must_use]
    pub fn definitions(&self) -> Vec<ToolDefinition> {
        self.executor
            .tools()
            .iter()
            .map(|t| ToolDefinition {
                name: t.name().to_string(),
                description: t.description().to_string(),
                parameters: t.input_schema(),
            })
            .collect()
    }

    /// Execute a tool by name with the given JSON input. Returns None if the
    /// tool name is not registered.
    pub async fn execute_by_name(
        &self,
        tool_name: &str,
        input: &str,
    ) -> Option<ToolResult> {
        let parsed_input: serde_json::Value = serde_json::from_str(input).unwrap_or(serde_json::json!({}));
        self.executor.execute_single(tool_name, parsed_input, None).await
    }

    #[must_use]
    pub fn clone_executor(&self) -> Arc<ToolExecutor> {
        Arc::new(self.executor.clone())
    }
}
