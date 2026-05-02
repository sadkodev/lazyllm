use crate::domain::config::{ConfigError, GlobalConfig};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

pub struct FileConfigRepository {
    config_path: PathBuf,
}

impl FileConfigRepository {
    pub fn new(config_path: PathBuf) -> Self {
        Self { config_path }
    }

    pub fn load(&self) -> Result<GlobalConfig, ConfigError> {
        if !self.config_path.exists() {
            let default_config = GlobalConfig::default();
            self.save(&default_config)?;
            return Ok(default_config);
        }

        let content = fs::read_to_string(&self.config_path)
            .map_err(|e| ConfigError::Io(e.to_string()))?;
        
        match toml::from_str::<GlobalConfig>(&content) {
            Ok(config) => Ok(config),
            Err(_) => {
                let migrated = Self::try_migrate_old_format(&content)?;
                let _ = self.save(&migrated);
                Ok(migrated)
            }
        }
    }

    pub fn save(&self, config: &GlobalConfig) -> Result<(), ConfigError> {
        if let Some(parent) = self.config_path.parent() {
            fs::create_dir_all(parent).map_err(|e| ConfigError::Io(e.to_string()))?;
        }

        let content = toml::to_string_pretty(config)
            .map_err(|e| ConfigError::Parse(e.to_string()))?;
        
        let mut file = fs::File::create(&self.config_path)
            .map_err(|e| ConfigError::Io(e.to_string()))?;
        
        file.write_all(content.as_bytes())
            .map_err(|e| ConfigError::Io(e.to_string()))?;
        
        Ok(())
    }

    fn try_migrate_old_format(content: &str) -> Result<GlobalConfig, ConfigError> {
        let mut table: toml::Value = toml::from_str(content)
            .map_err(|e| ConfigError::Parse(e.to_string()))?;
        
        if let Some(shortcuts) = table.get_mut("shortcuts") {
            if let Some(shortcuts_table) = shortcuts.as_table_mut() {
                let has_old_keys = shortcuts_table.contains_key("open_model_picker")
                    || shortcuts_table.contains_key("send_message")
                    || shortcuts_table.contains_key("clear_chat");

                if has_old_keys && !shortcuts_table.contains_key("normal") {
                    let open_model_str = shortcuts_table
                        .remove("open_model_picker")
                        .and_then(|v| v.as_str().map(String::from))
                        .unwrap_or_else(|| "Shift+Enter".to_string());
                    let send_msg_str = shortcuts_table
                        .remove("send_message")
                        .and_then(|v| v.as_str().map(String::from))
                        .unwrap_or_else(|| "Enter".to_string());
                    let clear_str = shortcuts_table
                        .remove("clear_chat")
                        .and_then(|v| v.as_str().map(String::from))
                        .unwrap_or_else(|| "Ctrl+l".to_string());

                    let mut normal = toml::Table::new();
                    normal.insert("quit".to_string(), toml::Value::String("q".to_string()));
                    normal.insert("enter_insert".to_string(), toml::Value::String("i".to_string()));
                    normal.insert("enter_visual".to_string(), toml::Value::String("v".to_string()));
                    normal.insert("enter_command".to_string(), toml::Value::String(":".to_string()));
                    normal.insert("show_help".to_string(), toml::Value::String("h".to_string()));
                    normal.insert("clear_chat".to_string(), toml::Value::String(clear_str));
                    normal.insert("open_model_picker".to_string(), toml::Value::String(open_model_str.clone()));
                    normal.insert("open_sessions".to_string(), toml::Value::String("Ctrl+s".to_string()));
                    normal.insert("open_shortcut_editor".to_string(), toml::Value::String("Ctrl+k".to_string()));

                    let mut insert = toml::Table::new();
                    insert.insert("send_message".to_string(), toml::Value::String(send_msg_str));
                    insert.insert("new_line".to_string(), toml::Value::String("Alt+Enter".to_string()));
                    insert.insert("enter_normal".to_string(), toml::Value::String("Esc".to_string()));
                    insert.insert("open_model_picker".to_string(), toml::Value::String(open_model_str));

                    let mut visual = toml::Table::new();
                    visual.insert("enter_normal".to_string(), toml::Value::String("Esc".to_string()));
                    visual.insert("open_search".to_string(), toml::Value::String("/".to_string()));
                    visual.insert("open_action_menu".to_string(), toml::Value::String("a".to_string()));

                    let mut command = toml::Table::new();
                    command.insert("execute".to_string(), toml::Value::String("Enter".to_string()));
                    command.insert("enter_normal".to_string(), toml::Value::String("Esc".to_string()));

                    shortcuts_table.insert("normal".to_string(), toml::Value::Table(normal));
                    shortcuts_table.insert("insert".to_string(), toml::Value::Table(insert));
                    shortcuts_table.insert("visual".to_string(), toml::Value::Table(visual));
                    shortcuts_table.insert("command".to_string(), toml::Value::Table(command));
                }
            }
        }

        let migrated_content = toml::to_string_pretty(&table)
            .map_err(|e| ConfigError::Serialize(e.to_string()))?;

        toml::from_str::<GlobalConfig>(&migrated_content)
            .map_err(|e| ConfigError::Parse(format!("Migration failed: {}", e)))
    }
}
