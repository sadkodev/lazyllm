use crate::domain::theme::Theme;
use std::fs;
use std::path::PathBuf;

pub struct ThemeRepository {
    path: PathBuf,
}

impl ThemeRepository {
    pub fn new() -> Self {
        let mut path = dirs::home_dir().expect("Could not find home directory");
        path.push(".config");
        path.push("lazyllm");
        path.push("themes.toml");
        Self { path }
    }

    pub fn load(&self) -> Theme {
        if !self.path.exists() {
            let default = Theme::default();
            let _ = self.save(&default);
            return default;
        }

        let content = fs::read_to_string(&self.path).unwrap_or_default();
        toml::from_str(&content).unwrap_or_else(|_| Theme::default())
    }

    pub fn save(&self, theme: &Theme) -> Result<(), String> {
        let toml = toml::to_string_pretty(theme).map_err(|e| e.to_string())?;
        fs::write(&self.path, toml).map_err(|e| e.to_string())?;
        Ok(())
    }
}
