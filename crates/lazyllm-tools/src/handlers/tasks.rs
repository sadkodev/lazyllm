//! Tasks tool — agent sub-task tracking, similar to Claude Code's `TodoWrite`.
//!
//! The model uses this tool to plan and track multi-step work. Each task
//! has a `content` (description) and a `status` (`pending/in_progress/completed`).
//! The tool is in-memory only — state is lost when the process restarts.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::RwLock;

use lazyllm_core::security::RiskLevel;
use lazyllm_core::tool::{Tool, ToolResult};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum TaskStatus {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "in_progress")]
    InProgress,
    #[serde(rename = "completed")]
    Completed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: u32,
    pub content: String,
    #[serde(default = "default_status")]
    pub status: TaskStatus,
    #[serde(default)]
    pub active_form: String,
}

fn default_status() -> TaskStatus {
    TaskStatus::Pending
}

#[derive(Default)]
pub struct TaskStore {
    tasks: Vec<Task>,
    next_id: u32,
}

impl TaskStore {
    pub fn add(&mut self, content: String, active_form: String) -> u32 {
        self.next_id += 1;
        let id = self.next_id;
        self.tasks.push(Task {
            id,
            content,
            status: TaskStatus::Pending,
            active_form,
        });
        id
    }

    pub fn update(&mut self, id: u32, status: TaskStatus) -> Result<(), String> {
        let task = self
            .tasks
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| format!("Task {id} not found"))?;
        task.status = status;
        Ok(())
    }

    #[must_use]
    pub fn list(&self) -> &[Task] {
        &self.tasks
    }

    pub fn clear(&mut self) {
        self.tasks.clear();
        self.next_id = 0;
    }

    #[must_use]
    pub fn render(&self) -> String {
        if self.tasks.is_empty() {
            return "No tasks yet. Use action=\"add\" to create tasks.".to_string();
        }
        let mut out = String::new();
        let pending = self
            .tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Pending)
            .count();
        let in_progress = self
            .tasks
            .iter()
            .filter(|t| t.status == TaskStatus::InProgress)
            .count();
        let completed = self
            .tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Completed)
            .count();
        out.push_str(&format!(
            "Tasks: {} pending, {} in_progress, {} completed (total {})\n\n",
            pending,
            in_progress,
            completed,
            self.tasks.len()
        ));
        for t in &self.tasks {
            let marker = match t.status {
                TaskStatus::Pending => "[ ]",
                TaskStatus::InProgress => "[>]",
                TaskStatus::Completed => "[x]",
            };
            out.push_str(&format!("{} #{}: {}\n", marker, t.id, t.content));
            if !t.active_form.is_empty() && t.status == TaskStatus::InProgress {
                out.push_str(&format!("    active: {}\n", t.active_form));
            }
        }
        out
    }
}

pub struct TasksTool {
    store: Arc<RwLock<TaskStore>>,
}

impl TasksTool {
    #[must_use]
    pub fn new() -> Self {
        Self {
            store: Arc::new(RwLock::new(TaskStore::default())),
        }
    }

    #[must_use]
    pub fn shared_store(&self) -> Arc<RwLock<TaskStore>> {
        self.store.clone()
    }
}

impl Default for TasksTool {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for TasksTool {
    fn name(&self) -> &'static str {
        "tasks"
    }

    fn description(&self) -> &'static str {
        "Manage a sub-task list to track progress on multi-step work. \
         Use action='add' to create tasks, 'update' to change status \
         (pending/in_progress/completed), 'list' to see current state, \
         'clear' to reset. Recommended for tasks with >3 steps. \
         The list is returned on every call so you can verify your plan."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Safe
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["add", "update", "list", "clear"],
                    "description": "Action to perform on the task list"
                },
                "tasks": {
                    "type": "array",
                    "description": "For action='add': array of {content, activeForm} objects",
                    "items": {
                        "type": "object",
                        "properties": {
                            "content": {
                                "type": "string",
                                "description": "Description of the task (imperative form, e.g. 'Read auth module')"
                            },
                            "activeForm": {
                                "type": "string",
                                "description": "Present continuous form shown when in_progress (e.g. 'Reading auth module')"
                            }
                        },
                        "required": ["content"]
                    }
                },
                "task_id": {
                    "type": "integer",
                    "description": "For action='update': the task ID to update"
                },
                "status": {
                    "type": "string",
                    "enum": ["pending", "in_progress", "completed"],
                    "description": "For action='update': the new status"
                }
            },
            "required": ["action"]
        })
    }

    async fn execute(&self, input: Value, _root_path: &Path) -> ToolResult {
        let action = match input.get("action").and_then(|v| v.as_str()) {
            Some(a) => a,
            None => return ToolResult::error("Missing required field: action"),
        };

        let mut store = self.store.write().await;
        match action {
            "add" => {
                let tasks = match input.get("tasks").and_then(|v| v.as_array()) {
                    Some(t) => t,
                    None => return ToolResult::error("'add' action requires a 'tasks' array"),
                };
                let mut added = Vec::new();
                for t in tasks {
                    let content = t
                        .get("content")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if content.is_empty() {
                        return ToolResult::error("Each task must have a non-empty 'content'");
                    }
                    let active_form = t
                        .get("activeForm")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let id = store.add(content, active_form);
                    added.push(id);
                }
                ToolResult::success(store.render())
            }
            "update" => {
                let id = match input.get("task_id").and_then(serde_json::Value::as_u64) {
                    Some(i) => i as u32,
                    None => return ToolResult::error("'update' action requires 'task_id'"),
                };
                let status_str = match input.get("status").and_then(|v| v.as_str()) {
                    Some(s) => s,
                    None => return ToolResult::error("'update' action requires 'status'"),
                };
                let status = match status_str {
                    "pending" => TaskStatus::Pending,
                    "in_progress" => TaskStatus::InProgress,
                    "completed" => TaskStatus::Completed,
                    other => {
                        return ToolResult::error(format!(
                            "Invalid status '{other}'. Use pending/in_progress/completed"
                        ))
                    }
                };
                if let Err(e) = store.update(id, status) {
                    return ToolResult::error(e);
                }
                ToolResult::success(store.render())
            }
            "list" => ToolResult::success(store.render()),
            "clear" => {
                store.clear();
                ToolResult::success("Task list cleared.".to_string())
            }
            other => ToolResult::error(format!(
                "Unknown action '{other}'. Use add/update/list/clear"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(content: &str, active_form: &str) -> Value {
        json!({
            "action": "add",
            "tasks": [{"content": content, "activeForm": active_form}]
        })
    }

    #[tokio::test]
    async fn add_creates_task() {
        let tool = TasksTool::new();
        let result = tool.execute(input("Read auth module", "Reading auth module"), Path::new(".")).await;
        assert!(!result.is_error, "expected success: {}", result.output);
        let store = tool.store.read().await;
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.list()[0].content, "Read auth module");
        assert_eq!(store.list()[0].status, TaskStatus::Pending);
    }

    #[tokio::test]
    async fn update_changes_status() {
        let tool = TasksTool::new();
        tool.execute(input("Task 1", ""), Path::new(".")).await;
        let result = tool.execute(
            json!({"action": "update", "task_id": 1, "status": "completed"}),
            Path::new("."),
        )
        .await;
        assert!(!result.is_error);
        let store = tool.store.read().await;
        assert_eq!(store.list()[0].status, TaskStatus::Completed);
    }

    #[tokio::test]
    async fn list_renders_correctly() {
        let tool = TasksTool::new();
        tool.execute(input("Task A", ""), Path::new(".")).await;
        tool.execute(input("Task B", "Working on B"), Path::new(".")).await;
        tool.execute(
            json!({"action": "update", "task_id": 1, "status": "completed"}),
            Path::new("."),
        )
        .await;
        tool.execute(
            json!({"action": "update", "task_id": 2, "status": "in_progress"}),
            Path::new("."),
        )
        .await;
        let result = tool.execute(json!({"action": "list"}), Path::new(".")).await;
        assert!(!result.is_error);
        let s = &result.output;
        assert!(s.contains("[x] #1: Task A"));
        assert!(s.contains("[>] #2: Task B"));
        assert!(s.contains("active: Working on B"));
    }

    #[tokio::test]
    async fn clear_resets_store() {
        let tool = TasksTool::new();
        tool.execute(input("Task 1", ""), Path::new(".")).await;
        let result = tool.execute(json!({"action": "clear"}), Path::new(".")).await;
        assert!(!result.is_error);
        let store = tool.store.read().await;
        assert_eq!(store.list().len(), 0);
    }

    #[tokio::test]
    async fn update_unknown_id_errors() {
        let tool = TasksTool::new();
        let result = tool.execute(
            json!({"action": "update", "task_id": 99, "status": "completed"}),
            Path::new("."),
        )
        .await;
        assert!(result.is_error);
        assert!(result.output.contains("not found"));
    }

    #[tokio::test]
    async fn missing_action_errors() {
        let tool = TasksTool::new();
        let result = tool.execute(json!({}), Path::new(".")).await;
        assert!(result.is_error);
    }

    #[tokio::test]
    async fn multiple_tasks_added() {
        let tool = TasksTool::new();
        let result = tool.execute(
            json!({
                "action": "add",
                "tasks": [
                    {"content": "A", "activeForm": ""},
                    {"content": "B", "activeForm": ""},
                    {"content": "C", "activeForm": ""}
                ]
            }),
            Path::new("."),
        )
        .await;
        assert!(!result.is_error);
        let store = tool.store.read().await;
        assert_eq!(store.list().len(), 3);
    }
}
