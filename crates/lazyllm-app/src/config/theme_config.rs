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
        let resolved_name = themes.themes.iter()
            .find(|t| t.name.to_lowercase() == name_lower)
            .or_else(|| themes.themes.iter().find(|t| t.name.to_lowercase() == "ocean-dark"))
            .map(|t| t.name.clone());

        // Detect "theme leaks": tokens that code references but this theme does
        // not define, which would silently fall back to a possibly-clashing
        // default.
        if let Some(ref rname) = resolved_name {
            let missing = find_missing_tokens(&content, rname);
            if !missing.is_empty() {
                tracing::warn!(
                    "THEME_LEAK | theme='{}' does not define {} token(s), falling back to defaults: {}",
                    rname,
                    missing.len(),
                    missing.join(", ")
                );
            }
        }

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

/// Parse raw `themes.toml` content and return the colour tokens that the
/// theme named `theme_name` does not define. Empty if the theme defines all
/// canonical tokens (or if the theme/table cannot be found).
fn find_missing_tokens(content: &str, theme_name: &str) -> Vec<String> {
    let Ok(raw) = toml::from_str::<toml::Value>(content) else {
        return Vec::new();
    };
    raw.get("themes")
        .and_then(|t| t.as_array())
        .and_then(|arr| {
            arr.iter().find(|t| {
                t.get("name")
                    .and_then(|n| n.as_str())
                    .map(|n| n.eq_ignore_ascii_case(theme_name))
                    .unwrap_or(false)
            })
        })
        .and_then(|t| t.get("colors"))
        .and_then(|c| c.as_table())
        .map(Theme::missing_color_keys)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_missing_tokens_should_report_undefined_tokens() {
        let toml = r#"
            [[themes]]
            name = "partial"
            [themes.colors]
            background = [0, 0, 0]
            foreground = [255, 255, 255]
        "#;
        let missing = find_missing_tokens(toml, "partial");
        assert!(missing.contains(&"fg_bold".to_string()));
        assert!(missing.contains(&"popup_border".to_string()));
        assert!(!missing.contains(&"background".to_string()));
    }

    #[test]
    fn find_missing_tokens_should_return_empty_for_unknown_theme() {
        let toml = r#"
            [[themes]]
            name = "exists"
            [themes.colors]
            background = [0, 0, 0]
        "#;
        assert!(find_missing_tokens(toml, "does-not-exist").is_empty());
    }

    #[test]
    fn find_missing_tokens_should_be_case_insensitive() {
        let toml = r#"
            [[themes]]
            name = "PipoNight"
            [themes.colors]
            background = [0, 0, 0]
        "#;
        let missing = find_missing_tokens(toml, "piponight");
        assert!(missing.contains(&"foreground".to_string()));
    }
}
