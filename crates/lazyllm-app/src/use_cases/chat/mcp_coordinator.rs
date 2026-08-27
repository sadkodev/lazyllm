//! MCP (Model Context Protocol) coordination.
//!
//! Holds the live MCP server configurations and the names of tools
//! registered via MCP. Used to:
//! - Surface "connected MCP servers" to the UI.
//! - Reconnect when the user edits the MCP config.
//! - Avoid spawning multiple client managers for the same server.

use std::sync::Arc;

use tokio::sync::RwLock;

use lazyllm_core::events::McpServerItem;
use lazyllm_tools::tool_server::ToolServerHandle;

use crate::config::mcp_config::McpServerConfig;

pub struct McpCoordinator {
    tool_names: Arc<RwLock<Vec<String>>>,
    configs: Arc<RwLock<Vec<McpServerConfig>>>,
    server_handle: ToolServerHandle,
}

impl McpCoordinator {
    #[must_use]
    pub fn new(server_handle: ToolServerHandle) -> Self {
        Self {
            tool_names: Arc::new(RwLock::new(Vec::new())),
            configs: Arc::new(RwLock::new(Vec::new())),
            server_handle,
        }
    }

    #[must_use]
    pub fn tool_names_handle(&self) -> Arc<RwLock<Vec<String>>> {
        self.tool_names.clone()
    }

    #[must_use]
    pub fn tool_names_list(&self) -> Vec<String> {
        self.tool_names.try_read().map(|n| n.clone()).unwrap_or_default()
    }

    #[must_use]
    pub fn tool_count(&self) -> usize {
        self.tool_names.try_read().map_or(0, |n| n.len())
    }

    #[must_use]
    pub fn servers_info(&self) -> Vec<McpServerItem> {
        let configs = self.configs.try_read().map(|g| g.clone()).unwrap_or_default();
        let tools = self.tool_names.try_read().map(|n| n.clone()).unwrap_or_default();
        if configs.is_empty() {
            return vec![];
        }
        configs
            .into_iter()
            .map(|cfg| McpServerItem {
                name: cfg.name.clone(),
                transport: cfg.transport.clone(),
                url: cfg.url,
                connected: !tools.is_empty(),
                tool_count: tools.len(),
            })
            .collect()
    }

    pub fn set_configs(&self, configs: Vec<McpServerConfig>) {
        if let Ok(mut guard) = self.configs.try_write() {
            *guard = configs;
        }
    }

    /// Drop existing MCP tool names and reconnect to all configured servers.
    pub async fn reconnect(&self) -> Vec<String> {
        let configs = self.configs.read().await.clone();
        if configs.is_empty() {
            return vec![];
        }
        {
            let mut names = self.tool_names.write().await;
            names.clear();
        }
        let manager = crate::mcp_client::McpClientManager::new(
            self.server_handle.clone(),
            self.tool_names.clone(),
        );
        manager.connect_all_now(&configs).await;
        self.tool_names.read().await.clone()
    }
}
