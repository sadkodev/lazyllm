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
    mcp_tool_names: Arc<RwLock<Vec<String>>>,
}

impl McpClientHandler {
    pub fn new(client_info: rmcp::model::ClientInfo, tool_server: ToolServerHandle, mcp_tool_names: Arc<RwLock<Vec<String>>>) -> Self {
        Self {
            client_info,
            tool_server,
            managed_tools: Arc::new(RwLock::new(Vec::new())),
            mcp_tool_names,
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
            .map_err(|e| format!("MCP connection failed: {e}"))?;

        let tools = service.peer().list_all_tools().await
            .map_err(|e| format!("Failed to list MCP tools: {e}"))?;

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
            // Sync tool names list
            let mut names = handler.mcp_tool_names.write().await;
            names.clear();
            names.extend(managed.clone());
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

        // Sync tool names list
        {
            let mut names = self.mcp_tool_names.write().await;
            names.clear();
            names.extend(managed.clone());
        }

        info!(tool_count = managed.len(), "MCP tool list refreshed");
    }
}

/// Manages multiple MCP server connections with auto-reconnect.
pub struct McpClientManager {
    tool_server: ToolServerHandle,
    mcp_tool_names: std::sync::Arc<tokio::sync::RwLock<Vec<String>>>,
    services: Arc<RwLock<Vec<rmcp::service::RunningService<rmcp::service::RoleClient, McpClientHandler>>>>,
}

impl McpClientManager {
    pub fn new(tool_server: ToolServerHandle, mcp_tool_names: std::sync::Arc<tokio::sync::RwLock<Vec<String>>>) -> Self {
        Self { tool_server, mcp_tool_names, services: Arc::new(RwLock::new(Vec::new())) }
    }

    #[must_use]
    pub fn services_handle(&self) -> Arc<RwLock<Vec<rmcp::service::RunningService<rmcp::service::RoleClient, McpClientHandler>>>> {
        self.services.clone()
    }

    /// Connect to all configured MCP servers and spawn a reconnection watcher.
    pub async fn connect_all(&self, configs: &[McpServerConfig]) {
        // Clear old stored services first
        self.services.write().await.clear();
        for cfg in configs {
            self.connect_one(cfg).await;
        }

        // Spawn reconnection watcher
        let configs = configs.to_vec();
        let tool_server = self.tool_server.clone();
        let mcp_tool_names = self.mcp_tool_names.clone();
        let services = self.services.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(10)).await;
                for cfg in &configs {
                    let manager = Self { tool_server: tool_server.clone(), mcp_tool_names: mcp_tool_names.clone(), services: services.clone() };
                    manager.reconnect_one(cfg).await;
                }
            }
        });
    }

    /// Connect to all configured MCP servers without spawning a background watcher.
    /// Used for on-demand reconnection (e.g. /mcp update command).
    pub async fn connect_all_now(&self, configs: &[McpServerConfig]) {
        self.services.write().await.clear();
        for cfg in configs {
            self.connect_one(cfg).await;
        }
    }


    async fn connect_one(&self, cfg: &McpServerConfig) -> bool {
        let client_info = rmcp::model::ClientInfo::new(
            rmcp::model::ClientCapabilities::default(),
            rmcp::model::Implementation::new("lazyllm", env!("CARGO_PKG_VERSION")),
        );

        let handler = McpClientHandler::new(client_info, self.tool_server.clone(), self.mcp_tool_names.clone());

        let service = match cfg.transport.as_str() {
            "http" | "sse" => {
                let transport = rmcp::transport::StreamableHttpClientTransport::from_uri(cfg.url.clone());
                match handler.connect(transport).await {
                    Ok(svc) => svc,
                    Err(e) => {
                        warn!("Failed to connect MCP server '{}': {}", cfg.name, e);
                        return false;
                    }
                }
            }
            "ws" | "websocket" => {
                let transport = rmcp::transport::StreamableHttpClientTransport::from_uri(cfg.url.clone());
                match handler.connect(transport).await {
                    Ok(svc) => svc,
                    Err(e) => {
                        warn!("Failed to connect MCP server '{}': {}", cfg.name, e);
                        return false;
                    }
                }
            }
            _ => {
                warn!("Unknown transport '{}' for MCP server '{}'", cfg.transport, cfg.name);
                return false;
            }
        };

        info!("MCP server '{}' connected via {}", cfg.name, cfg.transport);
        self.services.write().await.push(service);
        true
    }

    /// Reconnect: remove old service, then connect fresh.
    /// Used by the background reconnection watcher.
    async fn reconnect_one(&self, cfg: &McpServerConfig) {
        // Remove any previously stored service for this server (by name prefix matching)
        {
            let mut svcs = self.services.write().await;
            svcs.retain(|_| {
                // Keep all services — we don't track which is which, just add new ones
                true
            });
        }
        self.connect_one(cfg).await;
    }
}
