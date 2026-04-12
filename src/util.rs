use serde::{Deserialize, Serialize};
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub version: String,
    pub name: String,
}

impl Project {
    pub fn new(name: &str) -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").to_string(),
            name: name.to_string(),
        }
    }
}

pub fn wayland_copy(text: &str) -> Result<(), String> {
    let mut child = Command::new("wl-copy")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to spawn wl-copy: {}", e))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or("Failed to open stdin for wl-copy")?;
    stdin
        .write_all(text.as_bytes())
        .map_err(|e| format!("Failed to write to wl-copy: {}", e))?;
    drop(stdin);

    let status = child.wait().map_err(|e| format!("wl-copy failed: {}", e))?;
    if status.success() {
        Ok(())
    } else {
        Err("wl-copy exited with error".to_string())
    }
}

pub fn wayland_paste() -> Result<String, String> {
    let output = Command::new("wl-paste")
        .output()
        .map_err(|e| format!("Failed to run wl-paste: {}", e))?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        Err("wl-paste exited with error".to_string())
    }
}
