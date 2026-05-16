use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

#[derive(Clone, Copy)]
enum ClipboardBackend {
    Wayland,
    X11,
    Mac,
}

static CLIPBOARD_BACKEND: OnceLock<ClipboardBackend> = OnceLock::new();

fn detect_clipboard_backend() -> ClipboardBackend {
    if std::env::var("WAYLAND_DISPLAY").is_ok() || std::env::var("WAYLAND_SOCKET").is_ok() {
        ClipboardBackend::Wayland
    } else if std::env::var("DISPLAY").is_ok() {
        ClipboardBackend::X11
    } else {
        ClipboardBackend::Mac
    }
}

fn get_backend() -> ClipboardBackend {
    *CLIPBOARD_BACKEND.get_or_init(detect_clipboard_backend)
}

pub fn clipboard_copy(text: &str) -> Result<(), String> {
    match get_backend() {
        ClipboardBackend::Wayland => wayland_copy(text),
        ClipboardBackend::X11 => x11_copy(text),
        ClipboardBackend::Mac => mac_copy(text),
    }
}

pub fn clipboard_paste() -> Result<String, String> {
    match get_backend() {
        ClipboardBackend::Wayland => wayland_paste(),
        ClipboardBackend::X11 => x11_paste(),
        ClipboardBackend::Mac => mac_paste(),
    }
}

fn wayland_copy(text: &str) -> Result<(), String> {
    let mut child = Command::new("wl-copy")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to spawn wl-copy: {}", e))?;
    let mut stdin = child.stdin.take().ok_or("Failed to open stdin for wl-copy")?;
    stdin.write_all(text.as_bytes()).map_err(|e| format!("Failed to write to wl-copy: {}", e))?;
    drop(stdin);
    let status = child.wait().map_err(|e| format!("wl-copy failed: {}", e))?;
    if status.success() { Ok(()) } else { Err("wl-copy exited with error".to_string()) }
}

fn wayland_paste() -> Result<String, String> {
    let output = Command::new("wl-paste").output().map_err(|e| format!("Failed to run wl-paste: {}", e))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        Err("wl-paste exited with error".to_string())
    }
}

fn x11_copy(text: &str) -> Result<(), String> {
    let mut child = Command::new("xclip")
        .args(["-selection", "clipboard"])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to spawn xclip: {}", e))?;
    let mut stdin = child.stdin.take().ok_or("Failed to open stdin for xclip")?;
    stdin.write_all(text.as_bytes()).map_err(|e| format!("Failed to write to xclip: {}", e))?;
    drop(stdin);
    let status = child.wait().map_err(|e| format!("xclip failed: {}", e))?;
    if status.success() { Ok(()) } else { Err("xclip exited with error".to_string()) }
}

fn x11_paste() -> Result<String, String> {
    let output = Command::new("xclip")
        .args(["-selection", "clipboard", "-o"])
        .output()
        .map_err(|e| format!("Failed to run xclip: {}", e))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        Err("xclip exited with error".to_string())
    }
}

fn mac_copy(text: &str) -> Result<(), String> {
    let mut child = Command::new("pbcopy")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to spawn pbcopy: {}", e))?;
    let mut stdin = child.stdin.take().ok_or("Failed to open stdin for pbcopy")?;
    stdin.write_all(text.as_bytes()).map_err(|e| format!("Failed to write to pbcopy: {}", e))?;
    drop(stdin);
    let status = child.wait().map_err(|e| format!("pbcopy failed: {}", e))?;
    if status.success() { Ok(()) } else { Err("pbcopy exited with error".to_string()) }
}

fn mac_paste() -> Result<String, String> {
    let output = Command::new("pbpaste").output().map_err(|e| format!("Failed to run pbpaste: {}", e))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        Err("pbpaste exited with error".to_string())
    }
}
