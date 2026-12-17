pub mod git;
pub mod mode;
pub mod pwd;
pub mod runtime;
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

        let main_chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(45),
                Constraint::Percentage(10),
                Constraint::Percentage(45),
            ])
            .split(area);

        self.render_side(f, main_chunks[0], &self.config.left, true);
        self.render_center(f, main_chunks[1]);
        self.render_side(f, main_chunks[2], &self.config.right, false);
    }

    fn render_side(&self, f: &mut Frame, area: Rect, modules: &[String], is_left: bool) {
        let theme_bg = Theme::to_ratatui_color(self.theme.colors.background);
        let inactive_bg = self.theme.get_inactive();

        // Build each module once per frame (borrowing state, no clones).
        let built: Vec<(&str, Box<dyn BarModule + '_>)> = modules
            .iter()
            .filter_map(|name| self.create_module(name).map(|m| (name.as_str(), m)))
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

            if i == 0 {
                spans.push(Span::styled(
                    "\u{e0b6}",
                    Style::default().fg(current_bg).bg(theme_bg),
                ));
            }

            let icon = module.icon();
            if !icon.is_empty() {
                spans.push(Span::styled(
                    format!(" {} ", icon),
                    Style::default().fg(current_fg).bg(current_bg),
                ));
            }
            spans.push(Span::styled(
                format!("{} ", module.content()),
                Style::default().fg(current_fg).bg(current_bg),
            ));

            let next_bg = built
                .get(i + 1)
                .map_or(theme_bg, |(n, m)| bg_of(n, m.as_ref()));
            spans.push(Span::styled(
                "\u{e0b4}",
                Style::default().fg(current_bg).bg(next_bg),
            ));
        }

        let alignment = if is_left {
            ratatui::layout::Alignment::Left
        } else {
            ratatui::layout::Alignment::Right
        };
        f.render_widget(Paragraph::new(Line::from(spans)).alignment(alignment), area);
    }

    fn render_center(&self, f: &mut Frame, area: Rect) {
        let theme_fg = Theme::to_ratatui_color(self.theme.colors.foreground);
        f.render_widget(
            Paragraph::new(self.hint.as_str())
                .style(Style::default().fg(theme_fg).add_modifier(Modifier::DIM))
                .alignment(ratatui::layout::Alignment::Center),
            area,
        );
    }

    fn create_module(&self, name: &str) -> Option<Box<dyn BarModule + '_>> {
        match name {
            "mode" => Some(Box::new(mode::ModeModule::new(self.mode))),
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
            "runtime" => Some(Box::new(runtime::RuntimeModule::new())),
            _ => None,
        }
    }
}
