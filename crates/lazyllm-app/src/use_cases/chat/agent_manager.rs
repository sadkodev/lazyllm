//! Agent registry and active agent tracking.
//!
//! Owns the loaded agent set (`AgentRegistry`), the currently active agent
//! id, and a small count cache used by header/status UI rendering.
//!
//! The registry is read-mostly after startup: agents are loaded once from
//! disk via `load_agents` and only reloaded when the watcher fires. The
//! active agent id can be set/cleared at any time via the public methods.

use std::path::Path;
use std::sync::Arc;

use tokio::sync::RwLock;

use lazyllm_core::agent::{Agent, AgentRegistry};

pub struct AgentManager {
    registry: AgentRegistry,
    active_agent: Option<String>,
    /// Cached count of registered agents. Used by the header/status bar so
    /// the UI doesn't have to take a read lock on the full registry just to
    /// display a number.
    count_cache: Arc<RwLock<usize>>,
}

impl AgentManager {
    #[must_use]
    pub fn new() -> Self {
        Self {
            registry: AgentRegistry::new(),
            active_agent: None,
            count_cache: Arc::new(RwLock::new(1)),
        }
    }

    /// Load all agent `.md` files from `agents_dir` and rebuild the registry.
    pub fn load_agents(&mut self, agents_dir: &Path) -> Result<(), String> {
        self.registry = AgentRegistry::load_all(agents_dir).map_err(|e| e.to_string())?;
        self.refresh_count();
        Ok(())
    }

    pub fn set_active_agent(&mut self, agent_id: &str) -> Result<(), String> {
        if self.registry.find(agent_id).is_some() {
            self.active_agent = Some(agent_id.to_string());
            Ok(())
        } else {
            Err(format!("Agent '{agent_id}' not found"))
        }
    }

    pub fn clear_active_agent(&mut self) {
        self.active_agent = None;
    }

    #[must_use]
    pub fn active_agent(&self) -> Option<&Agent> {
        self.active_agent
            .as_ref()
            .and_then(|id| self.registry.find(id))
    }

    #[must_use]
    pub fn list_agents(&self) -> Vec<&Agent> {
        self.registry.list()
    }

    #[must_use]
    pub fn registry(&self) -> &AgentRegistry {
        &self.registry
    }

    #[must_use]
    pub fn count_handle(&self) -> Arc<RwLock<usize>> {
        self.count_cache.clone()
    }

    pub fn refresh_count(&self) {
        let count = self.registry.list().len();
        if let Ok(mut guard) = self.count_cache.try_write() {
            *guard = count;
        }
    }
}

impl Default for AgentManager {
    fn default() -> Self {
        Self::new()
    }
}
