pub mod git;
pub mod mode;
pub mod pwd;
pub mod session;
pub mod tokens;

use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};

use crate::components::TuiMode;
use lazyllm_core::config::{IconConfig, LinebarConfig};
use lazyllm_core::theme::Theme;

pub trait BarModule {
    fn icon(&self) -> &str;
    fn content(&self) -> String;
    fn color(&self, theme: &Theme) -> Color;
}

pub struct StatusBar {
    pub mode: TuiMode,
    /// Overrides the mode name (e.g. `V-LINE` while selecting in the chat).
    pub mode_label: Option<&'static str>,
    pub hint: String,
    pub session_id: String,
    pub pwd: String,
    pub git_branch: String,
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub context_tokens: u32,
    pub max_context_tokens: u32,
    pub theme: Theme,
    pub config: LinebarConfig,
    pub icons: IconConfig,
    pub streaming_chars: u32,
    pub is_streaming: bool,
    pub workspace: String,
}

impl StatusBar {
    pub fn render(&self, f: &mut Frame, area: Rect) {
        let theme_bg = Theme::to_ratatui_color(self.theme.colors.background);
        f.render_widget(Block::default().style(Style::default().bg(theme_bg)), area);

        // Sides take exactly the width of their content; the hint gets
        // whatever is left in the middle (and is dropped, not cut, if it
        // does not fit).
        // The right side (context usage) has priority; when space is short,
        // left modules are dropped from the end (git, then pwd), never `mode`.
        let width = area.width as usize;
        let right = self.side_spans(&self.config.right);
        let right_w = spans_width(&right).min(width);
        let mut keep = self.config.left.len();
        let left = loop {
            let spans = self.side_spans(&self.config.left[..keep]);
            if keep <= 1 || spans_width(&spans) + right_w <= width {
                break spans;
            }
            keep -= 1;
        };
        let left_w = spans_width(&left).min(width - right_w);

        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(left_w as u16),
                Constraint::Min(0),
                Constraint::Length(right_w as u16),
            ])
            .split(area);

        f.render_widget(Paragraph::new(Line::from(left)), chunks[0]);
        self.render_center(f, chunks[1]);
        f.render_widget(
            Paragraph::new(Line::from(right)).alignment(ratatui::layout::Alignment::Right),
            chunks[2],
        );
    }

    fn side_spans(&self, modules: &[String]) -> Vec<Span<'static>> {
        let theme_bg = Theme::to_ratatui_color(self.theme.colors.background);
        let inactive_bg = self.theme.get_inactive();

        // Build each module once per frame (borrowing state, no clones).
        // Modules with nothing to say (e.g. no git branch) are skipped.
        let built: Vec<(&str, Box<dyn BarModule + '_>)> = modules
            .iter()
            .filter_map(|name| self.create_module(name).map(|m| (name.as_str(), m)))
            .filter(|(_, m)| !m.content().is_empty())
            .collect();
        let bg_of = |name: &str, m: &dyn BarModule| {
            if name == "mode" { m.color(&self.theme) } else { inactive_bg }
        };

        let mut spans = Vec::with_capacity(built.len() * 4);
        for (i, (name, module)) in built.iter().enumerate() {
            let module_color = module.color(&self.theme);
            let current_bg = bg_of(name, module.as_ref());

            // 'mode' uses inverted colours; 'tokens' colours its text by usage.
            let current_fg = match *name {
                "mode" => self.theme.background(),
                "tokens" => module_color,
                _ => Theme::to_ratatui_color(self.theme.colors.foreground),
            };
            let mut body = Style::default().fg(current_fg).bg(current_bg);
            if *name == "mode" {
                body = body.add_modifier(Modifier::BOLD);
            }

            if i == 0 {
                spans.push(Span::styled(
                    "\u{e0b6}",
                    Style::default().fg(current_bg).bg(theme_bg),
                ));
            }

            let icon = module.icon();
            if !icon.is_empty() {
                spans.push(Span::styled(format!(" {} ", icon.trim_end()), body));
            } else {
                spans.push(Span::styled(" ", body));
            }
            spans.push(Span::styled(format!("{} ", module.content()), body));

            let next_bg = built
                .get(i + 1)
                .map_or(theme_bg, |(n, m)| bg_of(n, m.as_ref()));
            spans.push(Span::styled(
                "\u{e0b4}",
                Style::default().fg(current_bg).bg(next_bg),
            ));
        }
        spans
    }

    fn render_center(&self, f: &mut Frame, area: Rect) {
        use unicode_width::UnicodeWidthStr;
        // Keep one column of air on each side of the hint.
        if self.hint.is_empty() || self.hint.width() + 2 > area.width as usize {
            return;
        }
        f.render_widget(
            Paragraph::new(self.hint.as_str())
                .style(Style::default().fg(self.theme.fg_dim()))
                .alignment(ratatui::layout::Alignment::Center),
            area,
        );
    }

    fn create_module(&self, name: &str) -> Option<Box<dyn BarModule + '_>> {
        match name {
            "mode" => Some(Box::new(mode::ModeModule::new(self.mode, self.mode_label))),
            "pwd" => Some(Box::new(pwd::PwdModule::new(&self.pwd, &self.icons))),
            "git" => Some(Box::new(git::GitModule::new(&self.git_branch, &self.icons))),
            "tokens" => Some(Box::new(tokens::TokensModule::new(
                self.input_tokens,
                self.output_tokens,
                self.context_tokens,
                self.max_context_tokens,
                self.streaming_chars,
                self.is_streaming,
                &self.icons,
            ))),
            "session" => Some(Box::new(session::SessionModule::new(&self.session_id))),
            _ => None,
        }
    }
}

fn spans_width(spans: &[Span]) -> usize {
    use unicode_width::UnicodeWidthStr;
    spans.iter().map(|s| s.content.width()).sum()
}
