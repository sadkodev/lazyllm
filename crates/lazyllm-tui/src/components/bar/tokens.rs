use ratatui::style::Color;

use crate::components::bar::BarModule;
use lazyllm_core::config::IconConfig;
use lazyllm_core::theme::Theme;

pub struct TokensModule {
    input_tokens: u32,
    output_tokens: u32,
    context_tokens: u32,
    max_context_tokens: u32,
    streaming_chars: u32,
    is_streaming: bool,
    icons: IconConfig,
    theme: Theme,
}

impl TokensModule {
    pub fn new(
        input_tokens: u32,
        output_tokens: u32,
        context_tokens: u32,
        max_context_tokens: u32,
        streaming_chars: u32,
        is_streaming: bool,
        icons: IconConfig,
        theme: Theme,
    ) -> Self {
        Self {
            input_tokens,
            output_tokens,
            context_tokens,
            max_context_tokens,
            streaming_chars,
            is_streaming,
            icons,
            theme,
        }
    }

    /// Compact human-readable token count.
    ///  ≥1M → "2.1M" | ≥1K → "45.4K" | else → raw number
    /// Format token counts: raw numbers for small values, abbreviated for large
    fn format_tokens(n: u32) -> String {
        if n >= 1_000_000 {
            format!("{:.1}M", n as f32 / 1_000_000.0)
        } else if n >= 1_000 {
            format!("{:.1}K", n as f32 / 1_000.0)
        } else {
            n.to_string()
        }
    }

    /// Compact human-readable context display (same as format_tokens).
    fn format_context(n: u32) -> String {
        Self::format_tokens(n)
    }
}

impl BarModule for TokensModule {
    fn icon(&self) -> &str {
        self.icons.ctx.as_str()
    }

    fn content(&self) -> String {
        // Estimate streaming context during active generation (~3 chars/token for code/spanish)
        let estimated_context = if self.is_streaming {
            self.context_tokens + (self.streaming_chars / 3)
        } else {
            self.context_tokens
        };

        let percentage = if self.max_context_tokens > 0 {
            estimated_context as f32 / self.max_context_tokens as f32 * 100.0
        } else {
            0.0
        };

        // Show context used / max with percentage
        let context_display = Self::format_context(estimated_context);
        let max_display = Self::format_context(self.max_context_tokens);

        // Always show 1 decimal precision so movement is visible at all scales
        let pct_str = format!("{:.1}%", percentage);

        let display_str = format!(
            "{}/{} {}",
            context_display, max_display, pct_str
        );

        display_str
    }

    fn color(&self, theme: &Theme) -> Color {
        let estimated_context = if self.is_streaming {
            self.context_tokens + (self.streaming_chars / 3)
        } else {
            self.context_tokens
        };

        let percentage = if self.max_context_tokens > 0 {
            estimated_context as f32 / self.max_context_tokens as f32
        } else {
            0.0
        };

        if percentage > 0.85 {
            theme.error()
        } else if percentage > 0.40 {
            theme.warning() // Orange-ish in many themes
        } else {
            theme.success()
        }
    }
}
