use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

use crate::security::RiskLevel;
use crate::tool::ToolResult;
use crate::typed_tool::TypedTool;

/// Wraps an MCP server tool so it can be used as a LazyLLM Tool.
/// Pattern inspired by Rig's `McpTool` (tool/rmcp.rs).
pub struct McpTool {
    pub name: String,
    pub description_text: String,
    pub schema: Value,
    client: rmcp::service::ServerSink,
    input_schema_cache: Value,
}

impl McpTool {
    pub fn from_mcp_server(
        definition: rmcp::model::Tool,
        client: rmcp::service::ServerSink,
    ) -> Self {
        let schema = definition.schema_as_json_value();
        Self {
            name: definition.name.to_string(),
            description_text: definition.description
                .as_ref()
                .map(|d| d.to_string())
                .unwrap_or_default(),
            schema: schema.clone(),
            client,
            input_schema_cache: schema,
        }
    }
}

// ── Legacy Tool impl ──

#[async_trait]
impl crate::tool::Tool for McpTool {
    fn name(&self) -> &str { &self.name }

    fn description(&self) -> &str { &self.description_text }

    fn risk_level(&self) -> RiskLevel { RiskLevel::Low }

    fn input_schema(&self) -> Value { self.input_schema_cache.clone() }

    async fn execute(&self, input: Value, _root_path: &Path) -> ToolResult {
        let args: Option<rmcp::model::JsonObject> = if input.is_null() || input.as_object().map(|o| o.is_empty()).unwrap_or(false) {
            None
        } else {
            serde_json::from_value(input).ok()
        };

        let request = args
            .map(|arguments| {
                rmcp::model::CallToolRequestParams::new(self.name.clone())
                    .with_arguments(arguments)
            })
            .unwrap_or_else(|| rmcp::model::CallToolRequestParams::new(self.name.clone()));

        let result = match self.client.call_tool(request).await {
            Ok(r) => r,
            Err(e) => return ToolResult::error(format!("MCP tool error: {}", e)),
        };

        if let Some(true) = result.is_error {
            let error_msg: String = result.content.iter()
                .filter_map(|c| c.raw.as_text().map(|t| t.text.clone()))
                .collect::<Vec<_>>()
                .join("\n");
            if error_msg.is_empty() {
                return ToolResult::error("MCP tool returned an unspecified error");
            }
            return ToolResult::error(error_msg);
        }

        let mut content = String::new();
        for item in result.content {
            let chunk = match &item.raw {
                rmcp::model::RawContent::Text(raw) => raw.text.clone(),
                rmcp::model::RawContent::Image(raw) =>
                    format!("data:{};base64,{}", raw.mime_type, raw.data),
                rmcp::model::RawContent::Resource(raw) => match &raw.resource {
                    rmcp::model::ResourceContents::TextResourceContents { uri, mime_type, text, .. } =>
                        format!("{}{}:{}",
                            mime_type.as_ref().map(|m| format!("data:{m};")).unwrap_or_default(),
                            uri, text),
                    rmcp::model::ResourceContents::BlobResourceContents { uri, mime_type, blob, .. } =>
                        format!("{}{}:{}",
                            mime_type.as_ref().map(|m| format!("data:{m};")).unwrap_or_default(),
                            uri, blob),
                },
                _ => {
                    tracing::warn!("MCP tool '{}' returned unsupported content type", self.name);
                    continue;
                }
            };
            content.push_str(&chunk);
        }

        if content.is_empty() {
            ToolResult::success("MCP tool executed successfully (no text output)".to_string())
        } else {
            ToolResult::success(content)
        }
    }
}

// ── TypedTool implementation ──

#[derive(Debug, Serialize, Deserialize)]
pub struct McpToolArgs {
    #[serde(flatten)]
    pub args: Value,
}

#[derive(Debug, Serialize)]
pub struct McpToolOutput {
    pub content: String,
    pub tool_name: String,
}

#[derive(Debug, Serialize, Deserialize, thiserror::Error)]
#[error("MCP tool error: {0}")]
pub struct McpToolError(String);

#[async_trait]
impl TypedTool for McpTool {
    const NAME: &'static str = "mcp_tool";
    type Args = McpToolArgs;
    type Output = McpToolOutput;
    type Error = McpToolError;

    fn description(&self) -> &str { &self.description_text }
    fn risk_level(&self) -> RiskLevel { RiskLevel::Low }
    fn input_schema(&self) -> Value { self.input_schema_cache.clone() }

    async fn execute(&self, args: Self::Args, _root_path: &Path) -> Result<Self::Output, Self::Error> {
        let request_args: Option<rmcp::model::JsonObject> =
            if args.args.is_null() || args.args.as_object().map(|o| o.is_empty()).unwrap_or(false) {
                None
            } else {
                serde_json::from_value(args.args).ok()
            };

        let request = request_args
            .map(|arguments| {
                rmcp::model::CallToolRequestParams::new(self.name.clone())
                    .with_arguments(arguments)
            })
            .unwrap_or_else(|| rmcp::model::CallToolRequestParams::new(self.name.clone()));

        let result = self.client.call_tool(request).await
            .map_err(|e| McpToolError(format!("MCP call failed: {}", e)))?;

        if let Some(true) = result.is_error {
            let error_msg: String = result.content.iter()
                .filter_map(|c| c.raw.as_text().map(|t| t.text.clone()))
                .collect::<Vec<_>>()
                .join("\n");
            return Err(McpToolError(error_msg));
        }

        let mut content = String::new();
        for item in result.content {
            if let rmcp::model::RawContent::Text(raw) = &item.raw {
                content.push_str(&raw.text);
            }
        }

        Ok(McpToolOutput { content, tool_name: self.name.clone() })
    }
}
