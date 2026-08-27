use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// Persistent cache for Ollama /api/show model metadata.
/// Stored at ~/.`config/lazyllm/model_info.json`
/// Updated only when stale (older than TTL) or on explicit `/info` refresh.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfoCache {
    #[serde(default)]
    models: HashMap<String, CachedModelInfo>,
    #[serde(default = "default_ttl")]
    ttl_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedModelInfo {
    pub name: String,
    pub context_length: Option<u64>,
    pub parameter_count: Option<u64>,
    pub quantization: Option<String>,
    pub family: Option<String>,
    pub modified_at: SystemTime,
    pub source: ContextSource,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ContextSource {
    ApiShow,      // From Ollama /api/show model_info
    ApiShowParam, // From Ollama /api/show parameters
    Heuristic,    // Fallback based on model family
}

fn default_ttl() -> u64 {
    86400 // 24 hours
}

impl Default for ModelInfoCache {
    fn default() -> Self {
        Self {
            models: HashMap::new(),
            ttl_seconds: default_ttl(),
        }
    }
}

impl ModelInfoCache {
    #[must_use]
    pub fn cache_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("lazyllm")
            .join("model_info.json")
    }

    #[must_use]
    pub fn load() -> Self {
        let path = Self::cache_path();
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(cache) = serde_json::from_str::<Self>(&text) {
                return cache;
            }
        Self::default()
    }

    pub fn save(&self) {
        let path = Self::cache_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(&path, json);
        }
    }

    #[must_use]
    pub fn get(&self, model_name: &str) -> Option<&CachedModelInfo> {
        self.models.get(model_name)
    }

    #[must_use]
    pub fn is_stale(&self, model_name: &str) -> bool {
        if let Some(info) = self.get(model_name) {
            let elapsed = info.modified_at.elapsed().unwrap_or(Duration::MAX);
            elapsed.as_secs() > self.ttl_seconds
        } else {
            true
        }
    }

    pub fn insert(&mut self, model_name: String, info: CachedModelInfo) {
        self.models.insert(model_name, info);
        self.save();
    }

    /// Get context length from cache, returning the value and its source.
    #[must_use]
    pub fn get_context_length(&self,
        model_name: &str,
    ) -> Option<(u64, ContextSource)> {
        self.get(model_name).and_then(|info| {
            info.context_length.map(|ctx| (ctx, info.source.clone()))
        })
    }

    /// Invalidate and remove a model from cache.
    pub fn invalidate(&mut self, model_name: &str) {
        self.models.remove(model_name);
        self.save();
    }
}
