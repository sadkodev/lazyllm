use ratatui::style::Color;

use crate::components::bar::BarModule;
use lazyllm_core::theme::Theme;
use crate::components::TuiMode;

pub struct ModeModule {
    mode: TuiMode,
    label: Option<&'static str>,
}

impl ModeModule {
    pub fn new(mode: TuiMode, label: Option<&'static str>) -> Self {
        Self { mode, label }
    }
}

impl BarModule for ModeModule {
    fn icon(&self) -> &str {
        ""
    }

    fn content(&self) -> String {
        if let Some(label) = self.label {
            return label.to_string();
        }
        match self.mode {
            TuiMode::Normal => "NORMAL".to_string(),
            TuiMode::Insert => "INSERT".to_string(),
            TuiMode::Visual => "VISUAL".to_string(),
            TuiMode::Command => "COMMAND".to_string(),
            TuiMode::Watch => "WATCH".to_string(),
        }
    }

    fn color(&self, theme: &Theme) -> Color {
        match self.mode {
            TuiMode::Normal => Theme::to_ratatui_color(theme.colors.foreground),
            TuiMode::Insert => Theme::to_ratatui_color(theme.colors.success),
            TuiMode::Visual => Theme::to_ratatui_color(theme.colors.warning),
            TuiMode::Command => Theme::to_ratatui_color(theme.colors.error),
            TuiMode::Watch => Theme::to_ratatui_color(theme.colors.accent_primary),
        }
    }
}
