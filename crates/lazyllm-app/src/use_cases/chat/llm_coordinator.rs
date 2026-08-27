//! LLM provider registry and current-model tracking.
//!
//! Owns the active `LlmProvider`, an optional set of secondary providers
//! that can be swapped in via `switch_provider`, the current `Model`, and
//! an optional secondary model slot.
//!
//! This module is the single source of truth for "which provider should
//! answer the next prompt". Callers go through it instead of touching the
//! provider directly so we have one place to update if we ever need to
//! add provider-level caching, fallback routing, or per-model overrides.

use std::collections::HashMap;

use lazyllm_core::events::ModelInfo;
use lazyllm_core::llm::LlmError;
use lazyllm_core::model::Model;
use lazyllm_llm::provider::{LlmProvider, StatusLLM};

use crate::use_cases::chat::error::ChatServiceError;

pub struct LlmCoordinator {
    provider: Box<dyn LlmProvider + Send + Sync>,
    secondary_providers: HashMap<String, Box<dyn LlmProvider + Send + Sync>>,
    current_model: Model,
    secondary_model: Option<Model>,
}

impl LlmCoordinator {
    #[must_use]
    pub fn new(provider: Box<dyn LlmProvider + Send + Sync>, model: Model) -> Self {
        Self {
            provider,
            secondary_providers: HashMap::new(),
            current_model: model,
            secondary_model: None,
        }
    }

    pub fn set_secondary_model(&mut self, model: Model) {
        self.secondary_model = Some(model);
    }

    #[must_use]
    pub fn secondary_model(&self) -> Option<&Model> {
        self.secondary_model.as_ref()
    }

    pub fn set_provider(&mut self, provider: Box<dyn LlmProvider + Send + Sync>) {
        self.provider = provider;
    }

    /// Borrow the active provider. Used by orchestrators that need to call
    /// `generate_response_stream` directly (`agent_loop`, `chat_session`).
    #[must_use]
    pub fn provider(&self) -> &dyn LlmProvider {
        self.provider.as_ref()
    }

    #[must_use]
    pub fn current_model(&self) -> &Model {
        &self.current_model
    }

    pub fn set_model(&mut self, model: Model) {
        self.current_model = model;
    }

    #[must_use]
    pub fn context_limit(&self) -> usize {
        self.provider.get_context_limit()
    }

    /// Register a named provider for later activation via `switch_provider`.
    pub fn register_provider(&mut self, name: &str, provider: Box<dyn LlmProvider + Send + Sync>) {
        self.secondary_providers.insert(name.to_string(), provider);
    }

    /// Switch the active provider to a registered one. The current provider
    /// is saved back into the registry under its previous name.
    pub fn switch_provider(&mut self, name: &str) -> Result<(), String> {
        let current_name = self.provider_name().to_string();
        let new_provider = self
            .secondary_providers
            .remove(name)
            .ok_or_else(|| format!("Provider '{name}' not registered"))?;
        let old_provider = std::mem::replace(&mut self.provider, new_provider);
        self.secondary_providers.insert(current_name, old_provider);
        Ok(())
    }

    #[must_use]
    pub fn provider_names(&self) -> Vec<&String> {
        self.secondary_providers.keys().collect()
    }

    /// Returns the registry name of the currently active provider. For the
    /// initial provider there is no name — it is registered as `"default"`.
    #[must_use]
    pub fn provider_name(&self) -> &'static str {
        "default"
    }

    #[must_use]
    pub fn provider_count(&self) -> usize {
        self.secondary_providers.len() + 1
    }

    pub async fn list_models_detailed(&self) -> Result<Vec<ModelInfo>, ChatServiceError> {
        self.provider
            .list_models_detailed()
            .await
            .map_err(|e| ChatServiceError::ProviderError(e.to_string()))
    }

    pub async fn list_models(&self) -> Vec<String> {
        self.provider.list_models().await.unwrap_or_default()
    }

    pub async fn warm_cache(&self) {
        self.provider.warm_cache().await;
    }

    /// Test-only / status probe. Mirrors the `LlmProvider` trait method.
    pub async fn status(&self) -> Result<StatusLLM, LlmError> {
        self.provider.generate_status().await
    }
}
