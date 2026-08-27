use std::env;
use std::process::Command;

pub struct SystemInfo;

impl SystemInfo {
    #[must_use]
    pub fn get_pwd() -> String {
        env::current_dir().map_or_else(|_| "unknown".to_string(), |p| p.to_string_lossy().to_string())
    }

    #[must_use]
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

    #[must_use]
    pub fn get_full_environment() -> String {
        let os = std::env::consts::OS;
        let arch = std::env::consts::ARCH;
        let mut distro = "Unknown Linux".to_string();

        if let Ok(content) = std::fs::read_to_string("/etc/os-release") {
            for line in content.lines() {
                if line.starts_with("PRETTY_NAME=") {
                    distro = line.replace("PRETTY_NAME=", "").replace('"', "").clone();
                }
            }
        }

        let de = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "None".to_string());
        let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "None".to_string());
        let ignore = Self::get_ignore_dirs();

        format!("OS: {os}, Arch: {arch}, Distro: {distro}, DE/WM: {de}, Session: {session} | Ignore: {ignore}")
    }

    #[must_use]
    pub fn get_ignore_dirs() -> String {
        let common = ["dist", "build", ".next", "target", "node_modules", ".git", "__pycache__", ".cache", ".astro", ".env*"];
        let mut patterns: Vec<String> = common.iter().map(|s| format!("{s}/")).collect();
        let cwd = std::env::current_dir().unwrap_or_default();
        let gitignore_path = cwd.join(".gitignore");
        if let Ok(content) = std::fs::read_to_string(&gitignore_path) {
            for line in content.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') { continue; }
                let trimmed = line.trim_start_matches('/');
                if trimmed.is_empty() { continue; }
                let bare = trimmed.trim_end_matches('/').trim_end_matches('*');
                if !patterns.iter().any(|p| p.trim_end_matches('/').trim_end_matches('*') == bare) {
                    patterns.push(format!("{bare}/"));
                }
            }
        }
        patterns.dedup();
        patterns.join(", ")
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
