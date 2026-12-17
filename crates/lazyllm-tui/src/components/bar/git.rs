use ratatui::style::Color;

use crate::components::bar::BarModule;
use lazyllm_core::config::IconConfig;
use lazyllm_core::theme::Theme;

pub struct GitModule<'a> {
    branch: &'a str,
    icons: &'a IconConfig,
}

impl<'a> GitModule<'a> {
    pub fn new(branch: &'a str, icons: &'a IconConfig) -> Self {
        Self { branch, icons }
    }
}

impl BarModule for GitModule<'_> {
    fn icon(&self) -> &str {
        self.icons.git.as_str()
    }

    fn content(&self) -> String {
        self.branch.to_string()
    }

    fn color(&self, theme: &Theme) -> Color {
        theme.get_highlight()
    }
}
