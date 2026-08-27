//! Tool permission policy holder.
//!
//! The actual policy lives in `lazyllm_core::permissions::ToolPermissions`.
//! This module just owns the `Arc<Mutex<...>>` wrapper and exposes a setter
//! so callers don't have to know about the lock type.

use std::sync::Arc;

use tokio::sync::Mutex;

use lazyllm_core::permissions::ToolPermissions;

pub struct PermissionsHolder {
    inner: Arc<Mutex<ToolPermissions>>,
}

impl PermissionsHolder {
    #[must_use]
    pub fn new() -> Self {
        Self { inner: Arc::new(Mutex::new(ToolPermissions::new())) }
    }

    #[must_use]
    pub fn handle(&self) -> Arc<Mutex<ToolPermissions>> {
        self.inner.clone()
    }

    pub fn set(&mut self, perms: Arc<Mutex<ToolPermissions>>) {
        self.inner = perms;
    }
}

impl Default for PermissionsHolder {
    fn default() -> Self {
        Self::new()
    }
}
