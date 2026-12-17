use ratatui::style::Color;

use crate::components::bar::BarModule;
use lazyllm_core::config::IconConfig;
use lazyllm_core::theme::Theme;

pub struct TokensModule<'a> {
    input_tokens: u32,
    output_tokens: u32,
    context_tokens: u32,
    max_context_tokens: u32,
    streaming_chars: u32,
    is_streaming: bool,
    icons: &'a IconConfig,
}

impl<'a> TokensModule<'a> {
    pub fn new(
        input_tokens: u32,
        output_tokens: u32,
        context_tokens: u32,
        max_context_tokens: u32,
        streaming_chars: u32,
        is_streaming: bool,
        icons: &'a IconConfig,
    ) -> Self {
        Self {
            input_tokens,
            output_tokens,
            context_tokens,
            max_context_tokens,
            streaming_chars,
            is_streaming,
            icons,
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

    /// Context in use, including a live estimate of the answer being
    /// streamed (~3 chars/token).
    fn estimated_context(&self) -> u32 {
        if self.is_streaming {
            self.context_tokens + (self.streaming_chars / 3)
        } else {
            self.context_tokens
        }
    }

    /// Compact human-readable context display (same as format_tokens).
    fn format_context(n: u32) -> String {
        Self::format_tokens(n)
    }
}

impl BarModule for TokensModule<'_> {
    fn icon(&self) -> &str {
        self.icons.ctx.as_str()
    }

    fn content(&self) -> String {
        let used = self.estimated_context();
        let ratio = if self.max_context_tokens > 0 {
            (used as f32 / self.max_context_tokens as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        format!(
            "{} {}/{}",
            meter(ratio, METER_CELLS),
            Self::format_context(used),
            Self::format_context(self.max_context_tokens),
        )
    }

    fn color(&self, theme: &Theme) -> Color {
        let estimated_context = self.estimated_context();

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

const METER_CELLS: usize = 6;

/// `▰▰▰▱▱▱`-style gauge; any non-zero usage lights at least one cell.
fn meter(ratio: f32, cells: usize) -> String {
    let mut filled = (ratio * cells as f32).round() as usize;
    if ratio > 0.0 && filled == 0 {
        filled = 1;
    }
    let filled = filled.min(cells);
    format!("{}{}", "\u{25b0}".repeat(filled), "\u{25b1}".repeat(cells - filled))
}

#[cfg(test)]
mod tests {
    use super::meter;

    #[test]
    fn meter_fills_proportionally() {
        assert_eq!(meter(0.0, 6), "▱▱▱▱▱▱");
        assert_eq!(meter(0.01, 6), "▰▱▱▱▱▱");
        assert_eq!(meter(0.5, 6), "▰▰▰▱▱▱");
        assert_eq!(meter(1.0, 6), "▰▰▰▰▰▰");
        assert_eq!(meter(3.0, 6), "▰▰▰▰▰▰");
    }
}
