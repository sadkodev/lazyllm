use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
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
    /// Notify when any file transitions to Idle
    pub idle_notify: Arc<Notify>,
}

impl AgentContext {
    pub fn new() -> Self {
        Self {
            file_states: Arc::new(RwLock::new(HashMap::new())),
            idle_notify: Arc::new(Notify::new()),
        }
    }

    /// Transition a file to UserActive (cursor moved / text changed)
    pub async fn user_active(&self, file: impl AsRef<Path>, line: usize) {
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
        let mut states = self.file_states.write().await;
        let changed = states
            .get(file.as_ref())
            .map_or(true, |s| !matches!(s, FileState::Idle { .. }));
        states.insert(
            file.as_ref().to_path_buf(),
            FileState::Idle { since: Instant::now() },
        );
        // Only notify if we actually transitioned to Idle
        if changed {
            // Drop the lock before notifying
            drop(states);
            self.idle_notify.notify_waiters();
        }
    }

    /// Try to acquire a write lock for the agent.
    /// Returns true if acquired, false if user is active.
    pub async fn try_acquire(&self, file: impl AsRef<Path>, agent_id: &str) -> bool {
        let mut states = self.file_states.write().await;
        let path = file.as_ref().to_path_buf();
        match states.get(&path) {
            Some(FileState::UserActive { .. }) => false,
            _ => {
                states.insert(
                    path,
                    FileState::AgentLocked {
                        agent_id: agent_id.to_string(),
                        since: Instant::now(),
                    },
                );
                true
            }
        }
    }

    /// Release agent lock
    pub async fn release(&self, file: impl AsRef<Path>) {
        let mut states = self.file_states.write().await;
        states.insert(
            file.as_ref().to_path_buf(),
            FileState::Idle { since: Instant::now() },
        );
    }

    /// Wait until a file is not UserActive (blocks until CursorHold or timeout)
    pub async fn wait_for_idle(&self, file: impl AsRef<Path>) {
        loop {
            let state = self
                .file_states
                .read()
                .await
                .get(file.as_ref())
                .cloned();
            match state {
                Some(FileState::UserActive { .. }) => {
                    // Wait for a notification, but also time out every 500ms
                    // in case the notification was already consumed
                    tokio::select! {
                        _ = self.idle_notify.notified() => {}
                        _ = tokio::time::sleep(tokio::time::Duration::from_millis(500)) => {}
                    }
                }
                _ => break,
            }
        }
    }
}

impl Default for AgentContext {
    fn default() -> Self {
        Self::new()
    }
}
