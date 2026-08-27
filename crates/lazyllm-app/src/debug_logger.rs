use chrono::Local;
use std::sync::Mutex;

pub static DEBUG_LOGS: std::sync::LazyLock<Mutex<Vec<String>>> = std::sync::LazyLock::new(|| Mutex::new(Vec::new()));

pub fn log_debug(msg: impl Into<String>) {
    let timestamp = Local::now().format("%H:%M:%S%.3f");
    let formatted = format!("[{}] {}", timestamp, msg.into());
    if let Ok(mut logs) = DEBUG_LOGS.lock() {
        logs.push(formatted);
        if logs.len() > 200 {
            logs.remove(0);
        } // Keep last 200 logs
    }
}

pub fn get_logs() -> String {
    if let Ok(logs) = DEBUG_LOGS.lock() {
        logs.join("\n")
    } else {
        "Error accessing logs".to_string()
    }
}
