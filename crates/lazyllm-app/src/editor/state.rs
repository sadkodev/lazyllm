use std::collections::HashMap;
use std::path::{Path, PathBuf};
use lazyllm_core::editor::EditorPosition;
use crate::editor::interpreter::EditorChangeInterpreter;
use std::sync::Arc;
use std::time::Instant;
use std::time::Duration;
use tokio::sync::{Notify, RwLock};

/// State of a file being watched by the agent
#[derive(Debug, Clone)]
pub enum FileState {
    /// User is actively moving/typing in the file
    UserActive { last_seen: Instant, last_line: usize },
    /// User has been idle (no cursor movement/typing for a while)
    Idle { since: Instant },
    /// Agent currently holds exclusive write access
    AgentLocked { agent_id: String, since: Instant },
}

/// Shared context tracking file states across the IPC server and agent tools
#[derive(Debug, Clone)]
pub struct AgentContext {
    pub file_states: Arc<RwLock<HashMap<PathBuf, FileState>>>,
    pub idle_notify: Arc<Notify>,
    pub current_editor: Arc<RwLock<Option<EditorPosition>>>,
    pub interpreter: EditorChangeInterpreter,
}

impl AgentContext {
    pub fn new() -> Self {
        Self {
            file_states: Arc::new(RwLock::new(HashMap::new())),
            idle_notify: Arc::new(Notify::new()),
            current_editor: Arc::new(RwLock::new(None)),
            interpreter: EditorChangeInterpreter::new(),
        }
    }

    /// Transition a file to UserActive (cursor moved / text changed)
    pub async fn user_active(&self, file: impl AsRef<Path>, line: usize) {
        tracing::info!("File {:?} -> UserActive (line {})", file.as_ref(), line);
        let mut states = self.file_states.write().await;
        states.insert(
            file.as_ref().to_path_buf(),
            FileState::UserActive {
                last_seen: Instant::now(),
                last_line: line,
            },
        );
    }

    /// Transition a file to Idle (CursorHold received)
    pub async fn set_idle(&self, file: impl AsRef<Path>) {
        let path = file.as_ref().to_path_buf();
        let mut states = self.file_states.write().await;
        let was_active = states
            .get(&path)
            .map_or(false, |s| matches!(s, FileState::UserActive { .. }));
        let changed = states
            .get(&path)
            .map_or(true, |s| !matches!(s, FileState::Idle { .. }));
        states.insert(
            path.clone(),
            FileState::Idle { since: Instant::now() },
        );
        if changed {
            tracing::info!("File {:?} -> Idle{}", path, if was_active { " (CursorHold)" } else { "" });
            drop(states);
            self.idle_notify.notify_waiters();
        }
    }

    /// Try to acquire a write lock for the agent.
    /// Returns true if acquired, false if user is active.
    pub async fn try_acquire(&self, file: impl AsRef<Path>, agent_id: &str) -> bool {
        let mut states = self.file_states.write().await;
        let path = file.as_ref().to_path_buf();
        let acquired = match states.get(&path) {
            Some(FileState::UserActive { .. }) => false,
            _ => {
                states.insert(
                    path.clone(),
                    FileState::AgentLocked {
                        agent_id: agent_id.to_string(),
                        since: Instant::now(),
                    },
                );
                true
            }
        };
        if acquired {
            tracing::info!("Agent {} acquired lock on {:?}", agent_id, path);
        } else {
            tracing::debug!("Agent {} blocked on {:?} (user active)", agent_id, path);
        }
        acquired
    }

    /// Release agent lock
    pub async fn release(&self, file: impl AsRef<Path>) {
        let path = file.as_ref().to_path_buf();
        tracing::info!("Agent lock released on {:?}", path);
        let mut states = self.file_states.write().await;
        states.insert(
            path,
            FileState::Idle { since: Instant::now() },
        );
    }

    /// Wait until a file is not UserActive.
    /// Blocks until the user goes idle OR a maximum of 30 seconds,
    /// after which the agent proceeds regardless.
    pub async fn wait_for_idle(&self, file: impl AsRef<Path>) {
        let path = file.as_ref().to_path_buf();
        let deadline = Instant::now() + Duration::from_secs(30);
        tracing::debug!("Agent waiting for {:?} to become idle...", path);
        loop {
            if Instant::now() >= deadline {
                tracing::warn!("Agent timeout waiting for {:?} to become idle — proceeding anyway", path);
                break;
            }
            let state = self
                .file_states
                .read()
                .await
                .get(&path)
                .cloned();
            match state {
                Some(FileState::UserActive { .. }) => {
                    tokio::select! {
                        _ = self.idle_notify.notified() => {}
                        _ = tokio::time::sleep(tokio::time::Duration::from_millis(500)) => {}
                    }
                }
                _ => {
                    tracing::debug!("Agent continuing on {:?} (idle)", path);
                    break;
                }
            }
        }
    }

    /// Get the last known editor position (file, line, column, buffer)
    pub async fn current_position(&self) -> Option<EditorPosition> {
        self.current_editor.read().await.clone()
    }

    /// Update the current editor position (called by IPC reader on CursorMoved/BufEnter)
    pub async fn set_position(&self, pos: EditorPosition) {
        *self.current_editor.write().await = Some(pos);
    }

    /// Format recent editor activity for the system prompt
    pub async fn get_recent_activity(&self, current_file: Option<&str>) -> String {
        self.interpreter.get_recent_activity(current_file).await
    }
}

impl Default for AgentContext {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl lazyllm_core::editor::EditorClient for AgentContext {
    async fn current_position(&self) -> Option<lazyllm_core::editor::EditorPosition> {
        self.current_editor.read().await.clone()
    }
    async fn wait_for_idle(&self, file: std::path::PathBuf) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let state = {
                let states = self.file_states.read().await;
                states.get(&file).cloned()
            };
            match state {
                Some(crate::editor::state::FileState::Idle { .. }) => return,
                _ => {
                    if std::time::Instant::now() > deadline { return; }
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            }
        }
    }
}
