use ratatui::style::Color;

use crate::components::bar::BarModule;
use lazyllm_core::config::IconConfig;
use lazyllm_core::theme::Theme;

pub struct PwdModule<'a> {
    pwd: &'a str,
    icons: &'a IconConfig,
}

impl<'a> PwdModule<'a> {
    pub fn new(pwd: &'a str, icons: &'a IconConfig) -> Self {
        Self { pwd, icons }
    }
}

impl BarModule for PwdModule<'_> {
    fn icon(&self) -> &str {
        self.icons.pwd.as_str()
    }

    fn content(&self) -> String {
        shorten_path(self.pwd, dirs::home_dir().as_deref(), MAX_PWD_COLS)
    }

    fn color(&self, theme: &Theme) -> Color {
        Theme::to_ratatui_color(theme.colors.accent_secondary)
    }
}

/// Widest the working directory may get in the status bar.
const MAX_PWD_COLS: usize = 32;

/// `~` for the home directory, then keep trailing components until `max`
/// columns: `/home/me/labs/proj/crates/tui` → `…/crates/tui`.
pub(crate) fn shorten_path(pwd: &str, home: Option<&std::path::Path>, max: usize) -> String {
    use unicode_width::UnicodeWidthStr;
    let mut p = pwd.to_string();
    if let Some(home) = home.and_then(|h| h.to_str()) {
        if !home.is_empty() && (p == home || p.starts_with(&format!("{home}/"))) {
            p = format!("~{}", &p[home.len()..]);
        }
    }
    if p.width() <= max {
        return p;
    }
    let parts: Vec<&str> = p.split('/').filter(|c| !c.is_empty()).collect();
    let mut tail = String::new();
    for part in parts.iter().rev() {
        let candidate = if tail.is_empty() { part.to_string() } else { format!("{part}/{tail}") };
        if candidate.width() + 2 > max {
            break;
        }
        tail = candidate;
    }
    if tail.is_empty() {
        // A single component longer than `max`.
        let last = parts.last().copied().unwrap_or("");
        let keep: String = last.chars().rev().take(max.saturating_sub(1)).collect::<Vec<_>>().into_iter().rev().collect();
        return format!("…{keep}");
    }
    format!("…/{tail}")
}

#[cfg(test)]
mod tests {
    use super::shorten_path;
    use std::path::Path;

    #[test]
    fn replaces_home_with_tilde() {
        assert_eq!(shorten_path("/home/me/labs", Some(Path::new("/home/me")), 32), "~/labs");
        assert_eq!(shorten_path("/home/me", Some(Path::new("/home/me")), 32), "~");
        assert_eq!(shorten_path("/home/meow", Some(Path::new("/home/me")), 32), "/home/meow");
    }

    #[test]
    fn keeps_trailing_components_when_long() {
        let p = "/mnt/nvme-1/labs/lazyllm/crates/lazyllm-tui/src";
        let out = shorten_path(p, None, 24);
        assert_eq!(out, "…/crates/lazyllm-tui/src");
        assert!(out.chars().count() <= 24);
    }

    #[test]
    fn single_huge_component_is_cut_from_the_left() {
        let out = shorten_path("/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", None, 10);
        assert_eq!(out.chars().count(), 10);
        assert!(out.starts_with('…'));
    }
}
