use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

use lazyllm_core::editor::{TextChange, EditorPosition};

/// A human-readable activity entry with timestamp
#[derive(Debug, Clone)]
pub struct ActivityEntry {
    pub when: Instant,
    pub file: String,
    pub description: String,
}

/// Lightweight interpreter that converts raw editor events into
/// human-readable activity summaries for the agent system prompt.
#[derive(Debug, Clone)]
pub struct EditorChangeInterpreter {
    /// Ring buffer of recent activities (FIFO)
    entries: Arc<RwLock<VecDeque<ActivityEntry>>>,
    /// Max entries to keep
    max_entries: usize,
    /// How far back to report (e.g. 5 minutes)
    max_age: Duration,
}

impl EditorChangeInterpreter {
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: Arc::new(RwLock::new(VecDeque::with_capacity(20))),
            max_entries: 20,
            max_age: Duration::from_secs(300), // 5 minutes
        }
    }

    /// Register a cursor movement (debounced)
    pub async fn cursor_moved(&self, file: &str, position: &EditorPosition) {
        let desc = format!("cursor en línea {} columna {}", position.line, position.column);
        self.push(file, desc).await;
    }

    /// Register text changes with classified diffs
    pub async fn text_changed(&self, file: &str, changes: &[TextChange]) {
        for change in changes {
            let desc = match change.kind.as_str() {
                "comment" => format!(
                    "escribió un comentario en línea {} ({} líneas)",
                    change.start_line,
                    change.end_line.saturating_sub(change.start_line) + 1
                ),
                "debug" => format!(
                    "añadió debug logging (ej. console.log) en línea {} ({} líneas)",
                    change.start_line,
                    change.end_line.saturating_sub(change.start_line) + 1
                ),
                "todo" => format!(
                    "añadió un TODO/FIXME en línea {} ({} líneas)",
                    change.start_line,
                    change.end_line.saturating_sub(change.start_line) + 1
                ),
                "function" => format!(
                    "declaró una función/clase en línea {} ({} líneas)",
                    change.start_line,
                    change.end_line.saturating_sub(change.start_line) + 1
                ),
                "deleted" => format!(
                    "borró {} líneas desde línea {}",
                    change.end_line.saturating_sub(change.start_line) + 1,
                    change.start_line
                ),
                "modified" => format!(
                    "modificó línea {} ({} líneas)",
                    change.start_line,
                    change.end_line.saturating_sub(change.start_line) + 1
                ),
                "added" => format!(
                    "añadió {} líneas en línea {}",
                    change.end_line.saturating_sub(change.start_line) + 1,
                    change.start_line
                ),
                _ => format!(
                    "cambió {} líneas en línea {} ({})",
                    change.end_line.saturating_sub(change.start_line) + 1,
                    change.start_line,
                    change.description
                ),
            };
            self.push(file, desc).await;
        }
    }

    /// Register buffer save
    pub async fn buf_write_post(&self, file: &str) {
        self.push(file, "guardó el archivo".to_string()).await;
    }

    /// Register buffer enter
    pub async fn buf_enter(&self, file: &str) {
        self.push(file, format!("cambió al buffer '{file}'")).await;
    }

    /// Register idle state
    pub async fn cursor_hold(&self, file: &str, position: &EditorPosition) {
        self.push(file, format!(
            "cursor en línea {} (idle)",
            position.line
        )).await;
    }

    /// Format recent activity as bullet list for the system prompt
    pub async fn get_recent_activity(&self, _current_file: Option<&str>) -> String {
        let entries = self.entries.read().await;
        let now = Instant::now();
        let mut lines = Vec::new();

        for entry in entries.iter().rev() {
            if now.duration_since(entry.when) > self.max_age {
                break;
            }
            let ago = format_duration(now.duration_since(entry.when));
            lines.push(format!("  * ({}) {}", ago, entry.description));
        }

        if lines.is_empty() {
            return "Sin actividad reciente".to_string();
        }

        lines.join("\n")
    }

    async fn push(&self, file: &str, description: String) {
        let mut entries = self.entries.write().await;
        entries.push_back(ActivityEntry {
            when: Instant::now(),
            file: file.to_string(),
            description,
        });
        while entries.len() > self.max_entries {
            entries.pop_front();
        }
    }
}

fn format_duration(d: Duration) -> String {
    let secs = d.as_secs();
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}min", secs / 60)
    } else {
        format!("{}h", secs / 3600)
    }
}

impl Default for EditorChangeInterpreter {
    fn default() -> Self {
        Self::new()
    }
}
