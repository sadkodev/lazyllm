use std::path::PathBuf;
use std::sync::Arc;

use futures::stream::StreamExt;
use serde_json::Value;
use tokio::time::{timeout, Duration};

use crate::tool_trait::{Tool, ToolResult};
use tracing::{info, warn};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ToolRequest {
    pub tool_name: String,
    pub input: Value,
}

pub struct ToolExecutor {
    tools: Vec<Arc<dyn Tool>>,
    root_path: PathBuf,
    timeout_secs: u64,
    max_concurrent: usize,
}

impl Clone for ToolExecutor {
    fn clone(&self) -> Self {
        Self {
            tools: self.tools.clone(),
            root_path: self.root_path.clone(),
            timeout_secs: self.timeout_secs,
            max_concurrent: self.max_concurrent,
        }
    }
}

impl ToolExecutor {
    #[must_use]
    pub fn new(root_path: PathBuf) -> Self {
        Self {
            tools: Vec::new(),
            root_path,
            timeout_secs: 30,
            max_concurrent: 4,
        }
    }

    #[must_use]
    pub fn with_timeout(mut self, secs: u64) -> Self {
        self.timeout_secs = secs;
        self
    }

    #[must_use]
    pub fn with_max_concurrent(mut self, max: usize) -> Self {
        self.max_concurrent = max;
        self
    }

    pub fn register_tool(&mut self, tool: Arc<dyn Tool>) {
        self.tools.push(tool);
    }

    /// Project root every tool runs against.
    #[must_use]
    pub fn root_path(&self) -> &std::path::Path {
        &self.root_path
    }

    #[must_use]
    pub fn tools(&self) -> &Vec<Arc<dyn Tool>> {
        &self.tools
    }

    #[must_use]
    pub fn find_tool(&self, name: &str) -> Option<&Arc<dyn Tool>> {
        self.tools.iter().find(|t| t.name() == name)
    }

    #[must_use]
    pub fn tool_names(&self) -> Vec<String> {
        self.tools.iter().map(|t| t.name().to_string()).collect()
    }

    pub async fn execute_single(
        &self,
        name: &str,
        input: Value,
        allowed_tools: Option<&[Vec<String>]>,
    ) -> Option<ToolResult> {
        info!("TOOL_EXEC | name={} | timeout={}s | scoped={}", name, self.timeout_secs, allowed_tools.is_some());

        if let Some(tool_lists) = allowed_tools {
            let mut authorized = false;
            for allowed in tool_lists {
                if allowed.contains(&name.to_string()) {
                    authorized = true;
                    break;
                }
            }
            if !authorized {
                let auth_list: Vec<String> = tool_lists.iter().map(|v| v.join(", ")).collect();
                warn!("TOOL_SCOPE_DENY | name={} | authorized={}", name, auth_list.join("; "));
                return Some(ToolResult::error(format!(
                    "SYSTEM ERROR: Tool '{}' is strictly forbidden for this agent.                     Authorized tools: {}.                     Do NOT attempt to use forbidden tools. Adjust your strategy.",
                    name,
                    auth_list.join("; ")
                )));
            }
        }

        let tool = if let Some(t) = self.find_tool(name) {
            info!("TOOL_FIND | name={} | found=true", name);
            t
        } else {
            warn!("TOOL_NOT_FOUND | name={}", name);
            return None;
        };

        // Normalize first so field aliases (e.g. `path` -> `file`) can satisfy
        // required fields; validating the raw input would reject them.
        let normalized = tool.normalize_input(input);

        if let Err(reason) = tool.validate_input(&normalized) {
            warn!("TOOL_VALIDATE_FAIL | name={} | reason={}", name, reason);
            return Some(ToolResult::error(format!("Invalid input: {reason}")));
        }
        info!("TOOL_VALIDATE | name={} | input_valid=true", name);

        let root = self.root_path.clone();
        let tool_clone = Arc::clone(tool);
        let timeout_secs = self.timeout_secs;
        let name_owned = name.to_string();

        info!("TOOL_EXECUTING | name={} | timeout={}s", name_owned, timeout_secs);
        let exec_start = std::time::Instant::now();
        let result = timeout(
            Duration::from_secs(timeout_secs),
            tool_clone.execute(normalized, &root),
        )
        .await;
        let exec_elapsed_ms = exec_start.elapsed().as_millis();

        Some(if let Ok(tool_result) = result {
            info!(
                "TOOL_DONE | name={} | dur_ms={} | output={}bytes | is_error={}",
                name_owned, exec_elapsed_ms, tool_result.output.len(), tool_result.is_error
            );
            tool_result
        } else {
            warn!(
                "TOOL_TIMEOUT | name={} | exceeded_secs={} | elapsed_ms={}",
                name_owned, timeout_secs, exec_elapsed_ms
            );
            ToolResult::error(format!(
                "Tool '{name_owned}' timed out after {timeout_secs}s"
            ))
        })
    }

    /// Executes several requests concurrently (at most `max_concurrent` at a
    /// time) and returns one result per request **in the same order as the
    /// input**, so callers can pair each result with the call that produced it.
    ///
    /// Every request goes through [`Self::execute_single`], so scope checks,
    /// input normalization, validation, timeouts and logging are identical to
    /// the sequential path.
    pub async fn execute_parallel(
        &self,
        requests: Vec<ToolRequest>,
        allowed_tools: Option<&[Vec<String>]>,
    ) -> Vec<(String, ToolResult)> {
        futures::stream::iter(requests)
            .map(|req| async move {
                let result = self
                    .execute_single(&req.tool_name, req.input, allowed_tools)
                    .await
                    .unwrap_or_else(|| {
                        ToolResult::error(format!("Tool '{}' not found", req.tool_name))
                    });
                (req.tool_name, result)
            })
            .buffered(self.max_concurrent.max(1))
            .collect()
            .await
    }

}
