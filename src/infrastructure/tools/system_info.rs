use async_trait::async_trait;
use serde_json::{Value, json};
use std::path::Path;

use crate::domain::security::RiskLevel;
use crate::domain::tool::{Tool, ToolResult};
use crate::infrastructure::security::SystemInfo;

pub struct SystemInfoTool;

#[async_trait]
impl Tool for SystemInfoTool {
    fn name(&self) -> &str {
        "debug_system"
    }

    fn description(&self) -> &str {
        "Provides information about the current system, such as working directory and git branch."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Safe
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {},
            "required": []
        })
    }

    async fn execute(&self, _input: Value, _root_path: &Path) -> ToolResult {
        let pwd = SystemInfo::get_pwd();
        let branch = SystemInfo::get_git_branch().unwrap_or_else(|| "not a git repo".to_string());
        let os = std::env::consts::OS;
        let arch = std::env::consts::ARCH;

        let info = format!(
            "OS: {}\nArch: {}\nPWD: {}\nGit Branch: {}",
            os, arch, pwd, branch
        );

        ToolResult::success(info)
    }
}
