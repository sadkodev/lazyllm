use lazyllm_core::theme::Theme;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Serialize, Deserialize)]
struct ThemesFile {
    themes: Vec<Theme>,
}

pub struct ThemeRepository {
    path: PathBuf,
}

impl Default for ThemeRepository {
    fn default() -> Self {
        Self::new()
    }
}

impl ThemeRepository {
    #[must_use]
    pub fn new() -> Self {
        let mut path = dirs::home_dir().expect("Could not find home directory");
        path.push(".config");
        path.push("lazyllm");
        path.push("themes.toml");
        Self { path }
    }

    pub fn load(&self, name: &str) -> Theme {
        if !self.path.exists() {
            let default = Theme::default();
            let _ = self.save_all(std::slice::from_ref(&default));
            if name == default.name { return default; }
            // fallback
            return Theme::default();
        }

        let content = fs::read_to_string(&self.path).unwrap_or_default();
        let themes: ThemesFile = toml::from_str(&content).unwrap_or(ThemesFile { themes: vec![Theme::default()] });

        let name_lower = name.to_lowercase();
        let result = themes.themes.iter()
            .find(|t| t.name.to_lowercase() == name_lower)
            .cloned()
            .or_else(|| themes.themes.iter()
                .find(|t| t.name.to_lowercase() == "ocean-dark")
                .cloned());
        result.unwrap_or_else(Theme::default)
    }

    pub fn save_all(&self, themes: &[Theme]) -> Result<(), String> {
        let wrapper = ThemesFile { themes: themes.to_vec() };
        let toml = toml::to_string_pretty(&wrapper).map_err(|e| e.to_string())?;
        fs::write(&self.path, toml).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn save(&self, theme: &Theme) -> Result<(), String> {
        let content = fs::read_to_string(&self.path).unwrap_or_default();
        let mut themes: ThemesFile = toml::from_str(&content).unwrap_or(ThemesFile { themes: vec![] });

        let pos = themes.themes.iter().position(|t| t.name == theme.name);
        if let Some(i) = pos {
            themes.themes[i] = theme.clone();
        } else {
            themes.themes.push(theme.clone());
        }
        self.save_all(&themes.themes)
    }
}
