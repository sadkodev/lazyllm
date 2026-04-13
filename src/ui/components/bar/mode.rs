use ratatui::style::Color;

use super::BarModule;
use crate::domain::theme::Theme;
use crate::ui::components::Mode;

pub struct ModeModule {
    mode: Mode,
    theme: Theme,
}

impl ModeModule {
    pub fn new(mode: Mode, theme: Theme) -> Self {
        Self { mode, theme }
    }
}

impl BarModule for ModeModule {
    fn icon(&self) -> &str {
        ""
    }

    fn content(&self) -> String {
        match self.mode {
            Mode::Normal => "NORMAL".to_string(),
            Mode::Insert => "INSERT".to_string(),
            Mode::Visual => "VISUAL".to_string(),
            Mode::Command => "COMMAND".to_string(),
            Mode::Watch => "WATCH".to_string(),
        }
    }

    fn color(&self) -> Color {
        match self.mode {
            Mode::Normal => Theme::to_ratatui_color(self.theme.colors.accent_primary),
            Mode::Insert => Theme::to_ratatui_color(self.theme.colors.success),
            Mode::Visual => Theme::to_ratatui_color(self.theme.colors.warning),
            Mode::Command => Theme::to_ratatui_color(self.theme.colors.error),
            Mode::Watch => Theme::to_ratatui_color(self.theme.colors.accent_primary),
        }
    }
}
