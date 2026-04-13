use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use thiserror::Error;

use crate::{
    domain::model::ModelProvider,
    ui::icons::{
        ICON_AGENT, ICON_AI, ICON_COMMAND, ICON_CURSOR, ICON_MCP, ICON_MODEL, ICON_MODULE_GIT,
        ICON_PROMPT, ICON_READY, ICON_SKILL, ICON_SYSTEM, ICON_THINKING, ICON_USER, ICON_VISUAL,
    },
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GlobalConfig {
    pub providers: HashMap<String, ProviderConfig>,
    pub default_provider: String,
    pub ui: UiConfig,
    pub chat: ChatConfig,
    pub shortcuts: ShortcutConfig,
    pub session: SessionConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelConfig {
    pub name: String,
    pub provider: ModelProvider,
    pub max_tokens: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ShortcutConfig {
    pub open_model_picker: String,
    pub send_message: String,
    pub clear_chat: String,
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        Self {
            open_model_picker: "Shift+Enter".to_string(),
            send_message: "Enter".to_string(),
            clear_chat: "Ctrl+l".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum SessionStorageType {
    #[serde(rename = "sqlite")]
    Sqlite,
    #[serde(rename = "postgres")]
    Postgres,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionConfig {
    pub storage_type: SessionStorageType,
    pub sqlite_path: Option<String>,
    pub postgres_url: Option<String>,
    pub max_context_tokens: usize,
    pub auto_compact_threshold: f32,
    pub token_strategy: String,
    pub auto_compact: bool,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            storage_type: SessionStorageType::Sqlite,
            sqlite_path: None,
            postgres_url: None,
            max_context_tokens: 4096,
            auto_compact_threshold: 0.8,
            token_strategy: "truncate".to_string(),
            auto_compact: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderConfig {
    pub provider_type: String,
    pub base_url: String,
    pub api_key: Option<String>,
    pub default_model: String,
    pub models: Vec<String>,
    pub timeout: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UiConfig {
    pub theme: String,
    pub vim_mode: bool,
    pub show_line_numbers: bool,
    pub max_history_display: usize,
    pub linebar: LinebarConfig,
    pub icons: IconConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IconConfig {
    pub user: String,
    pub ai: String,
    pub system: String,
    pub thinking: String,
    pub ready: String,
    pub visual: String,
    pub prompt: String,
    pub command: String,
    pub cursor: String,
    pub agent: String,
    pub skill: String,
    pub mcp: String,
    pub model: String,
    pub git: String,
}

impl Default for IconConfig {
    fn default() -> Self {
        Self {
            user: ICON_USER.to_string(),
            ai: ICON_AI.to_string(),
            system: ICON_SYSTEM.to_string(),
            thinking: ICON_THINKING.to_string(),
            ready: ICON_READY.to_string(),
            visual: ICON_VISUAL.to_string(),
            prompt: ICON_PROMPT.to_string(),
            command: ICON_COMMAND.to_string(),
            cursor: ICON_CURSOR.to_string(),
            agent: ICON_AGENT.to_string(),
            skill: ICON_SKILL.to_string(),
            mcp: ICON_MCP.to_string(),
            model: ICON_MODEL.to_string(),
            git: ICON_MODULE_GIT.to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LinebarConfig {
    pub left: Vec<String>,
    pub center: Vec<String>,
    pub right: Vec<String>,
}

impl Default for LinebarConfig {
    fn default() -> Self {
        Self {
            left: vec!["mode".into(), "pwd".into(), "git".into()],
            center: vec!["hints".into()],
            right: vec!["tokens".into(), "session".into()],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChatConfig {
    pub max_tokens: u32,
    pub temperature: f32,
    pub system_prompt: Option<String>,
    pub auto_save: bool,
}

#[derive(Error, Debug)]
pub enum ConfigError {
    #[error("Configuration file not found")]
    NotFound,
    #[error("Failed to parse configuration: {0}")]
    Parse(String),
    #[error("Failed to serialize configuration: {0}")]
    Serialize(String),
    #[error("IO error: {0}")]
    Io(String),
    #[error("Invalid configuration: {0}")]
    Validation(String),
    #[error("Provider '{0}' not found")]
    ProviderNotFound(String),
}

impl Default for GlobalConfig {
    fn default() -> Self {
        let mut providers = HashMap::new();
        providers.insert(
            "ollama".to_string(),
            ProviderConfig {
                provider_type: "ollama".to_string(),
                base_url: "http://localhost:11434".to_string(),
                api_key: None,
                default_model: "qwen3:4b".to_string(),
                models: vec!["qwen3:4b".to_string(), "codellama".to_string()],
                timeout: 30,
            },
        );
        Self {
            providers,
            default_provider: "ollama".to_string(),
            ui: UiConfig {
                theme: "piponight".to_string(),
                vim_mode: true,
                show_line_numbers: true,
                max_history_display: 100,
                linebar: LinebarConfig::default(),
                icons: IconConfig::default(),
            },
            chat: ChatConfig {
                max_tokens: 2048,
                temperature: 0.7,
                system_prompt: None,
                auto_save: true,
            },
            shortcuts: ShortcutConfig::default(),
            session: SessionConfig::default(),
        }
    }
}

impl GlobalConfig {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if !self.providers.contains_key(&self.default_provider) {
            return Err(ConfigError::ProviderNotFound(self.default_provider.clone()));
        }
        Ok(())
    }
    pub fn get_provider(&self, name: &str) -> Result<&ProviderConfig, ConfigError> {
        self.providers
            .get(name)
            .ok_or_else(|| ConfigError::ProviderNotFound(name.to_string()))
    }
    pub fn get_default_provider(&self) -> Result<&ProviderConfig, ConfigError> {
        self.get_provider(&self.default_provider)
    }
}
