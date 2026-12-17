//! Mock Tool for integration tests.
//!
//! Returns a pre-programmed result without touching the filesystem.

use async_trait::async_trait;
use lazyllm_core::security::RiskLevel;
use lazyllm_core::tool::{Tool, ToolResult};
use serde_json::{json, Value};
use std::path::Path;

pub struct MockTool {
    name: String,
    result: String,
    is_error: bool,
    risk: RiskLevel,
}

impl MockTool {
    #[must_use]
    pub fn new(name: &str, result: &str) -> Self {
        Self {
            name: name.to_string(),
            result: result.to_string(),
            is_error: false,
            risk: RiskLevel::Safe,
        }
    }

    #[must_use]
    pub fn with_error(mut self, msg: &str) -> Self {
        self.result = msg.to_string();
        self.is_error = true;
        self
    }

    #[must_use]
    pub fn with_risk(mut self, risk: RiskLevel) -> Self {
        self.risk = risk;
        self
    }

    #[must_use]
    pub fn with_large_result(name: &str, size: usize) -> Self {
        Self::new(name, &"x".repeat(size))
    }
}

#[async_trait]
impl Tool for MockTool {
    fn name(&self) -> &str {
        &self.name
    }

    fn description(&self) -> &'static str {
        "Mock tool for testing"
    }

    fn risk_level(&self) -> RiskLevel {
        self.risk
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {},
            "required": []
        })
    }

    async fn execute(&self, _input: Value, _root_path: &Path) -> ToolResult {
        if self.is_error {
            ToolResult::error(self.result.clone())
        } else {
            ToolResult::success(self.result.clone())
        }
    }
}

/// Tool that echoes its input back, so each result can be traced to the call
/// that produced it.
pub struct EchoTool {
    name: String,
    risk: RiskLevel,
}

impl EchoTool {
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self { name: name.to_string(), risk: RiskLevel::Safe }
    }

    #[must_use]
    pub fn with_risk(mut self, risk: RiskLevel) -> Self {
        self.risk = risk;
        self
    }
}

#[async_trait]
impl Tool for EchoTool {
    fn name(&self) -> &str {
        &self.name
    }

    fn description(&self) -> &'static str {
        "Echo tool for testing"
    }

    fn risk_level(&self) -> RiskLevel {
        self.risk
    }

    fn input_schema(&self) -> Value {
        json!({"type": "object", "properties": {}, "required": []})
    }

    async fn execute(&self, input: Value, _root_path: &Path) -> ToolResult {
        ToolResult::success(format!("echo:{input}"))
    }
}

/// Tool whose output changes on every call ("v1", "v2", ...), to detect
/// stale cached results.
pub struct CounterTool {
    name: String,
    count: std::sync::atomic::AtomicUsize,
}

impl CounterTool {
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self { name: name.to_string(), count: std::sync::atomic::AtomicUsize::new(0) }
    }
}

#[async_trait]
impl Tool for CounterTool {
    fn name(&self) -> &str {
        &self.name
    }

    fn description(&self) -> &'static str {
        "Counter tool for testing"
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Safe
    }

    fn input_schema(&self) -> Value {
        json!({"type": "object", "properties": {}, "required": []})
    }

    async fn execute(&self, _input: Value, _root_path: &Path) -> ToolResult {
        let n = self.count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        ToolResult::success(format!("v{n}"))
    }
}
