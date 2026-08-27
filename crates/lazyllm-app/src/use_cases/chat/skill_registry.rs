//! Skill registry wrapper.
//!
//! Owns the loaded skill set (`SkillRegistry`) and a count cache. The
//! prompt builder pulls the rendered listing from this module via
//! `render_listing()` — `ChatService` is responsible for installing the
//! latest listing into `PromptBlocks` after each reload.

use std::path::Path;
use std::sync::Arc;

use tokio::sync::RwLock;

use lazyllm_core::skill::{Skill, SkillInfo, SkillRegistry};

pub struct SkillRegistryWrapper {
    registry: Arc<RwLock<SkillRegistry>>,
    count_cache: Arc<RwLock<usize>>,
}

impl SkillRegistryWrapper {
    #[must_use]
    pub fn new() -> Self {
        Self {
            registry: Arc::new(RwLock::new(SkillRegistry::new())),
            count_cache: Arc::new(RwLock::new(0)),
        }
    }

    /// Synchronous load. Used during startup before the runtime is fully
    /// async; falls back to `load_skills_async` for hot reloads.
    pub fn load(&mut self, project_root: &Path) -> Result<SkillListing, String> {
        let new_registry = SkillRegistry::load_all(project_root).map_err(|e| e.to_string())?;
        let listing = new_registry.render_listing();
        if let Ok(mut guard) = self.registry.try_write() {
            *guard = new_registry;
        }
        self.refresh_count();
        Ok(SkillListing(listing))
    }

    /// Async load — preferred for watcher-triggered reloads so we don't
    /// contend on the registry lock.
    pub async fn load_async(&mut self, project_root: &Path) -> Result<SkillListing, String> {
        let new_registry = SkillRegistry::load_all(project_root).map_err(|e| e.to_string())?;
        let listing = new_registry.render_listing();
        *self.registry.write().await = new_registry;
        self.refresh_count();
        Ok(SkillListing(listing))
    }

    #[must_use]
    pub fn handle(&self) -> Arc<RwLock<SkillRegistry>> {
        self.registry.clone()
    }

    #[must_use]
    pub fn count_handle(&self) -> Arc<RwLock<usize>> {
        self.count_cache.clone()
    }

    #[must_use]
    pub fn list(&self) -> Vec<Skill> {
        if let Ok(reg) = self.registry.try_read() {
            reg.list().into_iter().cloned().collect()
        } else {
            Vec::new()
        }
    }

    #[must_use]
    pub fn infos(&self) -> Vec<SkillInfo> {
        if let Ok(reg) = self.registry.try_read() {
            reg.skill_infos()
        } else {
            Vec::new()
        }
    }

    pub fn refresh_count(&self) {
        let count = if let Ok(reg) = self.registry.try_read() {
            reg.count()
        } else {
            0
        };
        if let Ok(mut guard) = self.count_cache.try_write() {
            *guard = count;
        }
    }
}

/// Returned by `load*` so the caller can install the latest listing into
/// the prompt builder without giving the skill module direct access to it.
pub struct SkillListing(pub String);

impl Default for SkillRegistryWrapper {
    fn default() -> Self {
        Self::new()
    }
}
