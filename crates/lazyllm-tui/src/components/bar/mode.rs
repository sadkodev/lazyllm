use ratatui::style::Color;

use crate::components::bar::BarModule;
use lazyllm_core::theme::Theme;
use crate::components::TuiMode;

pub struct ModeModule {
    mode: TuiMode,
    theme: Theme,
}

impl ModeModule {
    pub fn new(mode: TuiMode, theme: Theme) -> Self {
        Self { mode, theme }
    }
}

impl BarModule for ModeModule {
    fn icon(&self) -> &str {
        ""
    }

    fn content(&self) -> String {
        match self.mode {
            TuiMode::Normal => "NORMAL".to_string(),
            TuiMode::Insert => "INSERT".to_string(),
            TuiMode::Visual => "VISUAL".to_string(),
            TuiMode::Command => "COMMAND".to_string(),
            TuiMode::Watch => "WATCH".to_string(),
        }
    }

    fn color(&self) -> Color {
        match self.mode {
            TuiMode::Normal => Theme::to_ratatui_color(self.theme.colors.foreground),
            TuiMode::Insert => Theme::to_ratatui_color(self.theme.colors.success),
            TuiMode::Visual => Theme::to_ratatui_color(self.theme.colors.warning),
            TuiMode::Command => Theme::to_ratatui_color(self.theme.colors.error),
            TuiMode::Watch => Theme::to_ratatui_color(self.theme.colors.accent_primary),
        }
    }
}
