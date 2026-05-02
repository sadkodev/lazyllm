use std::env;
use std::process::Command;

pub struct SystemInfo;

impl SystemInfo {
    pub fn get_pwd() -> String {
        env::current_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| "unknown".to_string())
    }

    pub fn get_git_branch() -> Option<String> {
        let output = Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .output()
            .ok()?;

        if output.status.success() {
            let branch = String::from_utf8_lossy(&output.stdout).trim().to_string();
            Some(branch)
        } else {
            None
        }
    }

    pub fn get_full_environment() -> String {
        let os = std::env::consts::OS;
        let arch = std::env::consts::ARCH;
        let mut distro = "Unknown Linux".to_string();

        if let Ok(content) = std::fs::read_to_string("/etc/os-release") {
            for line in content.lines() {
                if line.starts_with("PRETTY_NAME=") {
                    distro = line.replace("PRETTY_NAME=", "").replace("\"", "").to_string();
                }
            }
        }

        let de = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "None".to_string());
        let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "None".to_string());

        format!("OS: {}, Arch: {}, Distro: {}, DE/WM: {}, Session: {}", os, arch, distro, de, session)
    }

    pub fn get_git_status() -> Result<String, String> {
        let output = Command::new("git")
            .args(["status", "--short"])
            .output()
            .map_err(|e| e.to_string())?;

        if output.status.success() {
            let status = String::from_utf8_lossy(&output.stdout).trim().to_string();
            Ok(if status.is_empty() {
                "clean".to_string()
            } else {
                format!("{} file(s) modified", status.lines().count())
            })
        } else {
            Err("not a git repository".to_string())
        }
    }
}
