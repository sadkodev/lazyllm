use crate::domain::config::{ConfigError, GlobalConfig};

pub trait ConfigRepository {
    fn load(&self) -> Result<GlobalConfig, ConfigError>;
    fn save(&self, config: &GlobalConfig) -> Result<(), ConfigError>;

    fn exists(&self) -> bool;
    fn create_default(&self) -> Result<(), ConfigError>;
}
