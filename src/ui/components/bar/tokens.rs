use ratatui::style::Color;

use super::BarModule;
use crate::domain::theme::Theme;

pub struct TokensModule {
    input_tokens: u32,
    output_tokens: u32,
    theme: Theme,
}

impl TokensModule {
    pub fn new(input_tokens: u32, output_tokens: u32, theme: Theme) -> Self {
        Self { input_tokens, output_tokens, theme }
    }
}

impl BarModule for TokensModule {
    fn icon(&self) -> &str {
        ""
    }

    fn content(&self) -> String {
        format!("IT:{} OT:{}", self.input_tokens, self.output_tokens)
    }

    fn color(&self) -> Color {
        Theme::to_ratatui_color(self.theme.colors.accent_secondary)
    }
}
