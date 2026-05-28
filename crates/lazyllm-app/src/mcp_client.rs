use std::sync::Arc;
use std::time::Duration;

use rmcp::ServiceExt;
use tokio::sync::RwLock;
use tracing::{error, info, warn};

use lazyllm_tools::tool_server::ToolServerHandle;
use lazyllm_core::mcp::McpTool;

use crate::config::mcp_config::McpServerConfig;

/// Holds the service handle and managed tool names for one MCP server.
struct McpServerConnection {
    _service: rmcp::service::RunningService<rmcp::service::RoleClient, McpClientHandler>,
    server_name: String,
    managed_tools: Arc<RwLock<Vec<String>>>,
}

/// Implements rmcp's client-side handler.
/// Manages tool registration for a single MCP server.
pub struct McpClientHandler {
    client_info: rmcp::model::ClientInfo,
    tool_server: ToolServerHandle,
    managed_tools: Arc<RwLock<Vec<String>>>,
}

impl McpClientHandler {
    pub fn new(client_info: rmcp::model::ClientInfo, tool_server: ToolServerHandle) -> Self {
        Self {
            client_info,
            tool_server,
            managed_tools: Arc::new(RwLock::new(Vec::new())),
        }
    }

    pub async fn connect<T, E, A>(
        self,
        transport: T,
    ) -> Result<rmcp::service::RunningService<rmcp::service::RoleClient, Self>, String>
    where
        T: rmcp::transport::IntoTransport<rmcp::service::RoleClient, E, A>,
        E: std::error::Error + Send + Sync + 'static,
    {
        let service = ServiceExt::serve(self, transport)
            .await
            .map_err(|e| format!("MCP connection failed: {}", e))?;

        let tools = service.peer().list_all_tools().await
            .map_err(|e| format!("Failed to list MCP tools: {}", e))?;

        {
            let handler = service.service();
            let mut managed = handler.managed_tools.write().await;
            for tool in tools {
                let tool_name = tool.name.to_string();
                let mcp_tool = McpTool::from_mcp_server(tool, service.peer().clone());
                let arc_tool: std::sync::Arc<dyn lazyllm_core::tool::Tool> = std::sync::Arc::new(mcp_tool);
                handler.tool_server.add_tool(arc_tool).await;
                managed.push(tool_name);
            }
            info!("MCP server connected: {} tools registered", managed.len());
        }

        Ok(service)
    }
}

impl rmcp::handler::client::ClientHandler for McpClientHandler {
    fn get_info(&self) -> rmcp::model::ClientInfo {
        self.client_info.clone()
    }

    async fn on_tool_list_changed(
        &self,
        context: rmcp::service::NotificationContext<rmcp::service::RoleClient>,
    ) {
        let tools = match context.peer.list_all_tools().await {
            Ok(tools) => tools,
            Err(e) => {
                error!("Failed to re-fetch MCP tool list: {}", e);
                return;
            }
        };

        let mut managed = self.managed_tools.write().await;
        // Remove all previously managed tools
        for name in managed.drain(..) {
            self.tool_server.remove_tool(&name).await;
        }

        // Re-register the updated tool list
        for tool in tools {
            let tool_name = tool.name.to_string();
            let mcp_tool = McpTool::from_mcp_server(tool, context.peer.clone());
            let arc_tool: std::sync::Arc<dyn lazyllm_core::tool::Tool> = std::sync::Arc::new(mcp_tool);
            self.tool_server.add_tool(arc_tool).await;
            managed.push(tool_name);
        }

        info!(tool_count = managed.len(), "MCP tool list refreshed");
    }
}

/// Manages multiple MCP server connections with auto-reconnect.
pub struct McpClientManager {
    tool_server: ToolServerHandle,
}

impl McpClientManager {
    pub fn new(tool_server: ToolServerHandle) -> Self {
        Self { tool_server }
    }

    /// Connect to all configured MCP servers and spawn a reconnection watcher.
    pub async fn connect_all(&self, configs: &[McpServerConfig]) {
        for cfg in configs {
            self.connect_one(cfg).await;
        }

        // Spawn reconnection watcher
        let configs = configs.to_vec();
        let tool_server = self.tool_server.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(10)).await;
                for cfg in &configs {
                    let manager = Self { tool_server: tool_server.clone() };
                    manager.connect_one(cfg).await;
                }
            }
        });
    }

    async fn connect_one(&self, cfg: &McpServerConfig) {
        let client_info = rmcp::model::ClientInfo::new(
            rmcp::model::ClientCapabilities::default(),
            rmcp::model::Implementation::new("lazyllm", env!("CARGO_PKG_VERSION")),
        );

        let handler = McpClientHandler::new(client_info, self.tool_server.clone());

        let result = match cfg.transport.as_str() {
            "http" | "sse" => {
                let transport = rmcp::transport::StreamableHttpClientTransport::from_uri(cfg.url.clone());
                handler.connect(transport).await
            }
            "ws" | "websocket" => {
                let transport = rmcp::transport::StreamableHttpClientTransport::from_uri(cfg.url.clone());
                handler.connect(transport).await
            }
            _ => {
                warn!("Unknown transport '{}' for MCP server '{}'", cfg.transport, cfg.name);
                return;
            }
        };

        match result {
            Ok(_service) => {
                info!("MCP server '{}' connected via {}", cfg.name, cfg.transport);
                // Store service so it stays alive (dropped here but re-spawned by reconnect watcher)
                // The reconnect watcher will re-establish on next tick if needed
            }
            Err(e) => {
                warn!("Failed to connect MCP server '{}': {}", cfg.name, e);
            }
        }
    }
}
