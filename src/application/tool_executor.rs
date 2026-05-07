use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use futures::stream::{FuturesUnordered, StreamExt};
use serde_json::Value;
use tokio::task::JoinHandle;
use tokio::time::{timeout, Duration};

use crate::domain::tool::{Tool, ToolResult};
use tracing::{info, warn};

/// A request to execute a single tool.
#[derive(Debug, Clone)]
pub struct ToolRequest {
    pub tool_name: String,
    pub input: Value,
}

/// Standalone tool executor with timeout enforcement and parallel dispatch.
pub struct ToolExecutor {
    tools: Vec<Arc<dyn Tool>>,
    root_path: PathBuf,
    timeout_secs: u64,
    max_concurrent: usize,
}

impl ToolExecutor {
    pub fn new(root_path: PathBuf) -> Self {
        Self {
            tools: Vec::new(),
            root_path,
            timeout_secs: 30,
            max_concurrent: 4,
        }
    }

    pub fn with_timeout(mut self, secs: u64) -> Self {
        self.timeout_secs = secs;
        self
    }

    pub fn with_max_concurrent(mut self, max: usize) -> Self {
        self.max_concurrent = max;
        self
    }

    pub fn register_tool(&mut self, tool: Arc<dyn Tool>) {
        self.tools.push(tool);
    }

    pub fn tools(&self) -> &Vec<Arc<dyn Tool>> {
        &self.tools
    }

    pub fn find_tool(&self, name: &str) -> Option<&Arc<dyn Tool>> {
        self.tools.iter().find(|t| t.name() == name)
    }

    pub fn tool_names(&self) -> Vec<String> {
        self.tools.iter().map(|t| t.name().to_string()).collect()
    }

    /// Execute a single tool by name with timeout, validation,
    /// and optional tool scoping (hard limit). If `allowed_tools` is set,
    /// non-whitelisted tools are rejected at the executor level.
    pub async fn execute_single(
        &self,
        name: &str,
        input: Value,
        allowed_tools: Option<&[Vec<String>]>,
    ) -> Option<ToolResult> {
        info!("TOOL_EXEC | name={} | timeout={}s | scoped={}", name, self.timeout_secs, allowed_tools.is_some());

        // HARD SCOPE CHECK: reject non-authorized tools at the executor level
        if let Some(tool_lists) = allowed_tools {
            let mut authorized = false;
            for allowed in tool_lists.iter() {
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

        let tool = match self.find_tool(name) {
            Some(t) => {
                info!("TOOL_FIND | name={} | found=true", name);
                t
            }
            None => {
                warn!("TOOL_NOT_FOUND | name={}", name);
                return None;
            }
        };

        if let Err(reason) = tool.validate_input(&input) {
            warn!("TOOL_VALIDATE_FAIL | name={} | reason={}", name, reason);
            return Some(ToolResult::error(format!("Invalid input: {}", reason)));
        }
        info!("TOOL_VALIDATE | name={} | input_valid=true", name);

        let normalized = tool.normalize_input(input);
        info!("TOOL_NORMALIZE | normalized");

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

        Some(match result {
            Ok(tool_result) => {
                info!(
                    "TOOL_DONE | name={} | dur_ms={} | output={}bytes | is_error={}",
                    name_owned, exec_elapsed_ms, tool_result.output.len(), tool_result.is_error
                );
                tool_result
            }
            Err(_) => {
                warn!(
                    "TOOL_TIMEOUT | name={} | exceeded_secs={} | elapsed_ms={}",
                    name_owned, timeout_secs, exec_elapsed_ms
                );
                ToolResult::error(format!(
                    "Tool '{}' timed out after {}s",
                    name_owned, timeout_secs
                ))
            }
        })
    }

    /// Execute multiple independent tool requests in parallel,
    /// optionally with tool scoping.
    pub async fn execute_parallel(
        &self,
        requests: Vec<ToolRequest>,
        allowed_tools: Option<&[Vec<String>]>,
    ) -> Vec<(String, ToolResult)> {
        if requests.is_empty() {
            return Vec::new();
        }

        let mut results = Vec::with_capacity(requests.len());
        let mut futures = FuturesUnordered::new();
        let mut request_iter = requests.into_iter();

        // Seed initial batch
        for _ in 0..self.max_concurrent {
            if let Some(req) = request_iter.next() {
                if let Some(tool) = self.find_tool(&req.tool_name) {
                    let allowed = allowed_tools.map(|lists| {
                        let mut combined = Vec::new();
                        for list in lists.iter() { combined.extend(list.iter().cloned()); }
                        combined
                    });
                    futures.push(Self::spawn_tool(tool, &self.root_path, self.timeout_secs, req, allowed));
                } else {
                    let tool_name = req.tool_name.clone();
                    results.push((
                        tool_name,
                        ToolResult::error(format!("Tool '{}' not found", req.tool_name)),
                    ));
                }
            }
        }

        // Drain/refill loop
        while let Some(Ok((tool_name, tool_result))) = futures.next().await {
            results.push((tool_name, tool_result));

            if let Some(req) = request_iter.next() {
                if let Some(tool) = self.find_tool(&req.tool_name) {
                    let allowed = allowed_tools.map(|lists| {
                        let mut combined = Vec::new();
                        for list in lists.iter() { combined.extend(list.iter().cloned()); }
                        combined
                    });
                    futures.push(Self::spawn_tool(tool, &self.root_path, self.timeout_secs, req, allowed));
                } else {
                    let tool_name = req.tool_name.clone();
                    results.push((
                        tool_name,
                        ToolResult::error(format!("Tool '{}' not found", req.tool_name)),
                    ));
                }
            }
        }

        results
    }

    fn spawn_tool(
        tool: &Arc<dyn Tool>,
        root: &Path,
        timeout_secs: u64,
        req: ToolRequest,
        allowed: Option<Vec<String>>,
    ) -> JoinHandle<(String, ToolResult)> {
        let tool_arc = Arc::clone(tool);
        let root_buf = root.to_path_buf();
        let tool_name = req.tool_name.clone();

        tokio::spawn(async move {
            let result = timeout(
                Duration::from_secs(timeout_secs),
                tool_arc.execute(req.input, &root_buf),
            )
            .await;

            (
                req.tool_name,
                match result {
                    Ok(r) => r,
                    Err(_) => ToolResult::error(format!(
                        "Tool '{}' timed out after {}s",
                        tool_name, timeout_secs
                    )),
                },
            )
        })
    }
}
