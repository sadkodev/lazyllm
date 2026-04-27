use async_trait::async_trait;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;

use crate::domain::security::RiskLevel;
use crate::domain::tool::{Tool, ToolResult};
use crate::infrastructure::security::SystemInfo;

pub struct EnvironmentTool;

#[async_trait]
impl Tool for EnvironmentTool {
    fn name(&self) -> &str {
        "get_environment"
    }

    fn description(&self) -> &str {
        "Gathers detailed information about the host environment: OS distribution, kernel, WM/DE, shell, and user info."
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
        // 1. Try Fastfetch first
        if let Ok(output) = Command::new("fastfetch").arg("--stdout").output() {
            if output.status.success() {
                return ToolResult::success(String::from_utf8_lossy(&output.stdout).to_string());
            }
        }

        // 2. Fallback to manual detection
        let mut info = Vec::new();
        info.push("Note: fastfetch not found, using manual fallback.".to_string());

        // 1. Basic OS/Arch
        info.push(format!("OS: {}", std::env::consts::OS));
        info.push(format!("Arch: {}", std::env::consts::ARCH));

        // 2. Distro Info
        if let Ok(output) = Command::new("cat").arg("/etc/os-release").output() {
            let content = String::from_utf8_lossy(&output.stdout);
            for line in content.lines() {
                if line.starts_with("PRETTY_NAME=") {
                    info.push(format!("Distro: {}", line.replace("PRETTY_NAME=", "").replace("\"", "")));
                }
            }
        }

        // 3. Kernel
        if let Ok(output) = Command::new("uname").arg("-sr").output() {
            info.push(format!("Kernel: {}", String::from_utf8_lossy(&output.stdout).trim()));
        }

        // 4. Window Manager / Desktop Environment
        let de = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "Unknown".to_string());
        let wm = std::env::var("XDG_SESSION_DESKTOP").unwrap_or_else(|_| "Unknown".to_string());
        info.push(format!("Desktop: {}, Session: {}", de, wm));
        
        if let Ok(display) = std::env::var("WAYLAND_DISPLAY") {
            info.push(format!("Display Protocol: Wayland ({})", display));
        } else if let Ok(display) = std::env::var("DISPLAY") {
            info.push(format!("Display Protocol: X11 ({})", display));
        }

        // 5. Shell
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "Unknown".to_string());
        info.push(format!("Shell: {}", shell));

        // 6. Project Context
        info.push(format!("Project PWD: {}", SystemInfo::get_pwd()));
        if let Some(branch) = SystemInfo::get_git_branch() {
            info.push(format!("Git Branch: {}", branch));
        }

        ToolResult::success(info.join("\n"))
    }
}
