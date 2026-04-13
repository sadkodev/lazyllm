use ratatui::style::Color;

use super::BarModule;
use crate::domain::config::IconConfig;
use crate::domain::theme::Theme;

pub struct PwdModule {
    pwd: String,
    icons: IconConfig,
    theme: Theme,
}

impl PwdModule {
    pub fn new(pwd: String, icons: IconConfig, theme: Theme) -> Self {
        Self { pwd, icons, theme }
    }
}

impl BarModule for PwdModule {
    fn icon(&self) -> &str {
        self.icons.ready.as_str()
    }

    fn content(&self) -> String {
        self.pwd.clone()
    }

    fn color(&self) -> Color {
        Theme::to_ratatui_color(self.theme.colors.accent_secondary)
    }
}
