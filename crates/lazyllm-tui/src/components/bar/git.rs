use ratatui::style::Color;

use crate::components::bar::BarModule;
use lazyllm_core::config::IconConfig;
use lazyllm_core::theme::Theme;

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

    fn color(&self, theme: &Theme) -> Color {
        theme.get_highlight()
    }
}
