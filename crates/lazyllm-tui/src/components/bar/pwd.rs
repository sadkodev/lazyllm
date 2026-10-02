use ratatui::style::Color;

use crate::components::bar::BarModule;
use lazyllm_core::config::IconConfig;
use lazyllm_core::theme::Theme;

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
        self.icons.pwd.as_str()
    }

    fn content(&self) -> String {
        self.pwd.clone()
    }

    fn color(&self, theme: &Theme) -> Color {
        Theme::to_ratatui_color(theme.colors.accent_secondary)
    }
}
