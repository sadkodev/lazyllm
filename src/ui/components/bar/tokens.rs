use ratatui::style::Color;

use super::BarModule;
use crate::domain::theme::Theme;

pub struct TokensModule {
    input_tokens: u32,
    output_tokens: u32,
    context_tokens: u32,
    max_context_tokens: u32,
    theme: Theme,
}

impl TokensModule {
    pub fn new(input_tokens: u32, output_tokens: u32, context_tokens: u32, max_context_tokens: u32, theme: Theme) -> Self {
        Self { input_tokens, output_tokens, context_tokens, max_context_tokens, theme }
    }
}

impl BarModule for TokensModule {
    fn icon(&self) -> &str {
        "󱥸" // Thinking/Token icon
    }

    fn content(&self) -> String {
        let percentage = if self.max_context_tokens > 0 {
            self.context_tokens as f32 / self.max_context_tokens as f32 * 100.0
        } else {
            0.0
        };

        format!(" CTX:{}/{} ({:.1}%)", 
            self.context_tokens,
            self.max_context_tokens,
            percentage
        )
    }

    fn color(&self) -> Color {
        let percentage = if self.max_context_tokens > 0 {
            self.context_tokens as f32 / self.max_context_tokens as f32
        } else {
            0.0
        };

        if percentage > 0.85 {
            Color::Red
        } else if percentage > 0.60 {
            Color::LightYellow // Orange-ish in many themes
        } else {
            Color::LightGreen
        }
    }
}
