use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

/// Info about a single workspace (project).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    pub name: String,
    pub root_path: String,
}

impl WorkspaceInfo {
    pub fn new(name: impl Into<String>, root_path: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            root_path: root_path.into(),
        }
    }
}

/// Persistent workspace registry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceState {
    /// Active workspace name (used for DB path and session filtering).
    pub active: String,
    /// Registry of all known workspaces keyed by name.
    pub workspaces: HashMap<String, WorkspaceInfo>,
    /// Default workspace to fall back to.
    pub default: WorkspaceInfo,
}

impl Default for WorkspaceState {
    fn default() -> Self {
        let mut workspaces = HashMap::new();
        workspaces.insert(
            "default".to_string(),
            WorkspaceInfo::new("default", std::env::var("HOME").unwrap_or_else(|_| ".".to_string())),
        );
        Self {
            active: "default".to_string(),
            default: WorkspaceInfo::new("default", "."),
            workspaces,
        }
    }
}

impl WorkspaceState {
    /// File path for persistence: ~/.config/lazyllm/workspaces.json
    fn config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("lazyllm")
            .join("workspaces.json")
    }

    /// Load from disk or create fresh.
    #[must_use]
    pub fn load_or_default() -> Self {
        let path = Self::config_path();
        if let Ok(data) = std::fs::read_to_string(&path)
            && let Ok(state) = serde_json::from_str::<Self>(&data) {
                return state;
            }
        // If can't load, create a default and save it.
        let state = Self::default();
        let _ = state.save();
        state
    }

    /// Save to disk atomically.
    pub fn save(&self) -> Result<(), String> {
        let path = Self::config_path();
        let parent = path.parent().ok_or("No parent dir")?;
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&path, json).map_err(|e| e.to_string())
    }

    /// Get the active workspace info.
    #[must_use]
    pub fn active_workspace(&self) -> &WorkspaceInfo {
        self.workspaces
            .get(&self.active)
            .unwrap_or(&self.default)
    }

    /// Get active workspace name.
    #[must_use]
    pub fn active_name(&self) -> &str {
        &self.active
    }

    /// Change active workspace by name.
    pub fn switch_workspace(&mut self, name: &str) {
        if self.workspaces.contains_key(name) {
            self.active = name.to_string();
        }
    }

    /// Register a new workspace from a root path.
    pub fn register_workspace(&mut self,
        name: impl Into<String>,
        root_path: impl Into<String>,
    ) {
        let info = WorkspaceInfo::new(name.into(), root_path.into());
        self.workspaces.insert(info.name.clone(), info);
    }

    /// Auto-register current directory as a workspace if new, then set it active.
    /// Returns the workspace name used.
    pub fn activate_or_register_current_dir(&mut self,
        current_dir: &str,
    ) -> String {
        // Build a name from the dir: /a/b/c → "c"
        let name = dir_to_name(current_dir);

        // Register if not known
        if !self.workspaces.contains_key(&name) {
            self.register_workspace(&name, current_dir);
        }

        // Set active
        self.active = name.clone();
        let _ = self.save();
        name
    }

    /// Directory path for the active workspace's DB.
    #[must_use]
    pub fn active_db_dir() -> PathBuf {
        match Self::config_path().parent() {
            Some(p) => p.join("workspaces"),
            None => PathBuf::from("workspaces"),
        }
    }

    /// DB path for a named workspace: ~/.config/lazyllm/workspaces/{name}/sessions.db
    #[must_use]
    pub fn db_path_for(name: &str) -> PathBuf {
        Self::active_db_dir().join(name).join("sessions.db")
    }

    /// DB path for the active workspace.
    #[must_use]
    pub fn active_db_path(&self) -> PathBuf {
        Self::db_path_for(&self.active)
    }
}

/// Derive a workspace name from a directory path.
/// E.g. "/mnt/nvme-1/labs/lazyllm" → "lazyllm"
#[must_use]
pub fn dir_to_name(dir: &str) -> String {
    std::path::Path::new(dir)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("default")
        .to_lowercase()
        .replace([' ', '.'], "_")
}
