use lazyllm_core::theme::Theme;
use ratatui::style::Color;

use crate::components::bar::BarModule;

pub struct RuntimeModule;

impl RuntimeModule {
    pub fn new() -> Self {
        Self
    }
}

impl BarModule for RuntimeModule {
    fn icon(&self) -> &str {
        "\u{e6a7} "
    }

    fn content(&self) -> String {
        "rust 1.85".to_string()
    }

    fn color(&self, theme: &Theme) -> Color {
        theme.bar_runtime()
    }
}
