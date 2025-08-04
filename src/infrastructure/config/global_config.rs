use crate::application::ports::chat_repository::ConfigRepository;
use crate::domain::config::{ConfigError, GlobalConfig};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

//TODO: Implement config
pub struct FileConfigRepository {
    path: PathBuf,
}

impl FileConfigRepository {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl ConfigRepository for FileConfigRepository {
    fn load(&self) -> Result<GlobalConfig, ConfigError> {
        let content = fs::read_to_string(&self.path).map_err(|e| ConfigError::Io(e.to_string()))?;
        toml::from_str(&content).map_err(|e| ConfigError::Parse(e.to_string()))
    }

    fn save(&self, config: &GlobalConfig) -> Result<(), ConfigError> {
        let toml =
            toml::to_string_pretty(config).map_err(|e| ConfigError::Serialize(e.to_string()))?;
        let mut file = fs::File::create(&self.path).map_err(|e| ConfigError::Io(e.to_string()))?;
        file.write_all(toml.as_bytes())
            .map_err(|e| ConfigError::Io(e.to_string()))
    }

    fn exists(&self) -> bool {
        todo!()
    }

    fn create_default(&self) -> Result<(), ConfigError> {
        todo!()
    }
}
