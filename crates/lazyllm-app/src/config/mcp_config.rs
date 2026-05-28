use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Deserialize)]
pub struct McpServerConfig {
    pub name: String,
    #[serde(default)]
    pub transport: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct McpConfig {
    #[serde(default)]
    pub reconnect: McpReconnectConfig,
    #[serde(default)]
    pub servers: Vec<McpServerConfig>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct McpReconnectConfig {
    #[serde(default = "def_true")]
    pub auto_reconnect: bool,
    #[serde(default = "def_delay")]
    pub reconnect_delay_ms: u64,
}

fn def_true() -> bool { true }
fn def_delay() -> u64 { 5000 }
