use ratatui::style::Color;

use super::BarModule;
use crate::domain::config::IconConfig;
use crate::domain::theme::Theme;

pub struct GitModule {
    branch: String,
    icons: IconConfig,
    theme: Theme,
}

impl GitModule {
    pub fn new(branch: String, icons: IconConfig, theme: Theme) -> Self {
        Self {
            branch,
            icons,
            theme,
        }
    }
}

impl BarModule for GitModule {
    fn icon(&self) -> &str {
        self.icons.git.as_str()
    }

    fn content(&self) -> String {
        self.branch.clone()
    }

    fn color(&self) -> Color {
        self.theme.get_highlight()
    }
}
