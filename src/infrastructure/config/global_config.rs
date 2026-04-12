use crate::application::ports::chat_repository::ConfigRepository;
use crate::domain::config::{ConfigError, GlobalConfig};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

pub struct FileConfigRepository {
    path: PathBuf,
}

impl FileConfigRepository {
    pub fn new() -> Self {
        let mut path = dirs::home_dir().expect("Could not find home directory");
        path.push(".config");
        path.push("lazyllm");
        if !path.exists() {
            let _ = fs::create_dir_all(&path);
        }
        path.push("config.toml");
        Self { path }
    }
}

impl ConfigRepository for FileConfigRepository {
    fn load(&self) -> Result<GlobalConfig, ConfigError> {
        if !self.path.exists() {
            let default = GlobalConfig::default();
            self.save(&default)?;
            return Ok(default);
        }

        let content = fs::read_to_string(&self.path).map_err(|e| ConfigError::Io(e.to_string()))?;

        // --- SMART LOAD: Try to parse, if fails, fallback to default or merge ---
        match toml::from_str::<GlobalConfig>(&content) {
            Ok(config) => Ok(config),
            Err(e) => {
                // If it fails because of missing fields (like 'shortcuts'),
                // we'll log it and return a default one for safety,
                // but in a real app we'd merge the existing one with defaults.
                crate::application::log_debug(format!(
                    "Config parse error: {}. Recreating with defaults.",
                    e
                ));
                let default = GlobalConfig::default();
                let _ = self.save(&default);
                Ok(default)
            }
        }
    }

    fn save(&self, config: &GlobalConfig) -> Result<(), ConfigError> {
        let toml =
            toml::to_string_pretty(config).map_err(|e| ConfigError::Serialize(e.to_string()))?;
        let mut file = fs::File::create(&self.path).map_err(|e| ConfigError::Io(e.to_string()))?;
        file.write_all(toml.as_bytes())
            .map_err(|e| ConfigError::Io(e.to_string()))
    }

    fn exists(&self) -> bool {
        self.path.exists()
    }
    fn create_default(&self) -> Result<(), ConfigError> {
        self.save(&GlobalConfig::default())
    }
}
