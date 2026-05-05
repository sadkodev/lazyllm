use ratatui::style::Color;

use super::BarModule;
use crate::domain::config::IconConfig;
use crate::domain::theme::Theme;

pub struct TokensModule {
    input_tokens: u32,
    output_tokens: u32,
    context_tokens: u32,
    max_context_tokens: u32,
    icons: IconConfig,
    theme: Theme,
}

impl TokensModule {
    pub fn new(input_tokens: u32, output_tokens: u32, context_tokens: u32, max_context_tokens: u32, icons: IconConfig, theme: Theme) -> Self {
        Self { input_tokens, output_tokens, context_tokens, max_context_tokens, icons, theme }
    }

    /// Compact human-readable token count.
    ///  ≥1M → "2.1M" | ≥1K → "45.4K" | else → raw number
    fn format_tokens(n: u32) -> String {
        if n >= 1_000_000 {
            format!("{:.1}M", n as f32 / 1_000_000.0)
        } else if n >= 1_000 {
            format!("{:.1}K", n as f32 / 1_000.0)
        } else {
            n.to_string()
        }
    }
}

impl BarModule for TokensModule {
    fn icon(&self) -> &str {
        self.icons.ctx.as_str()
    }

    fn content(&self) -> String {
        let percentage = if self.max_context_tokens > 0 {
            self.context_tokens as f32 / self.max_context_tokens as f32 * 100.0
        } else {
            0.0
        };

        format!(" {} / {:.0}%",
            Self::format_tokens(self.context_tokens),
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
