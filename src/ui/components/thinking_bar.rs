use rand::Rng;
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Style},
    text::Span,
    widgets::Paragraph,
};

const THINKING_TEXT: &str = "THINKING...";
const TOOL_TEXT: &str = "EXECUTING TOOL...";
const GLYPHS: &[char] = &[
    '▓', '▒', '░', '█', '▄', '▀', '■', '□', '▪', '▫', '⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇',
    '⠏', '⚡', '⚙', '🌀', '⌛',
];

#[derive(Default)]
pub struct ThinkingBar {
    pub is_active: bool,
    pub tool_active: bool,
    pub search_query: Option<String>,
    animation_tick: usize,
}

impl ThinkingBar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        let text_style = if self.tool_active {
            Style::default().fg(Color::Cyan)
        } else if self.is_active {
            Style::default().fg(Color::Yellow)
        } else {
            Style::default().fg(Color::DarkGray)
        };

        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(area);

        // Left side: Animated status text
        let status = if self.tool_active {
            self.get_glitch_text(TOOL_TEXT)
        } else if self.is_active {
            self.get_animated_text()
        } else {
            "IDLE".to_string()
        };
        let status_paragraph =
            Paragraph::new(Span::styled(status, text_style)).alignment(Alignment::Left);
        f.render_widget(status_paragraph, chunks[0]);

        // Right side: Hints
        let hints = Span::styled(
            "ESC: Cancel | TAB: Send to Agent | Ctrl+Alt: View Stdout",
            Style::default().fg(Color::DarkGray),
        );
        let hints_paragraph = Paragraph::new(hints).alignment(Alignment::Right);
        f.render_widget(hints_paragraph, chunks[1]);
    }

    pub fn tick(&mut self) {
        if self.is_active || self.tool_active {
            self.animation_tick = self.animation_tick.wrapping_add(1);
        }
    }

    fn get_animated_text(&self) -> String {
        let mut rng = rand::thread_rng();
        THINKING_TEXT
            .chars()
            .enumerate()
            .map(|(i, c)| {
                if self.animation_tick.wrapping_sub(i * 2) % 20 < 5 {
                    GLYPHS[rng.gen_range(0..GLYPHS.len())]
                } else {
                    c
                }
            })
            .collect()
    }

    fn get_glitch_text(&self, text: &str) -> String {
        let mut rng = rand::thread_rng();
        text.chars()
            .enumerate()
            .map(|(_, c)| {
                // Higher glitch probability for tool execution
                if rng.gen_bool(0.15) {
                    GLYPHS[rng.gen_range(0..GLYPHS.len())]
                } else {
                    c
                }
            })
            .collect()
    }
}
