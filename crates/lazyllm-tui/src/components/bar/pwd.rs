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
        self.pwd.to_string()
    }

    fn color(&self, theme: &Theme) -> Color {
        Theme::to_ratatui_color(theme.colors.accent_secondary)
    }
}
