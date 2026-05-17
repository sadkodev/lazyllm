use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Style, Modifier},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
    text::{Line, Span},
};

use lazyllm_core::security::RiskLevel;
use crate::components::theme_tokens;

pub struct PermissionBar {
    pub tool_name: String,
    pub args_preview: String,
    pub risk_level: RiskLevel,
}

impl PermissionBar {
    pub fn new(tool_name: String, args_preview: String, risk_level: RiskLevel) -> Self {
        let preview = if args_preview.len() > 80 {
            format!("{}...", &args_preview[..args_preview.ceil_char_boundary(77)])
        } else {
            args_preview
        };
        Self {
            tool_name,
            args_preview: preview,
            risk_level,
        }
    }

    pub fn render(&self, f: &mut Frame, area: Rect) {
        let risk_icon = match self.risk_level {
            RiskLevel::Medium => "\u{26a1}",
            RiskLevel::High => "\u{26a0}",
            RiskLevel::Critical => "\u{1f6ab}",
            _ => "\u{1f527}",
        };

        let risk_color = match self.risk_level {
            RiskLevel::Medium => Color::Yellow,
            RiskLevel::High => Color::LightRed,
            RiskLevel::Critical => Color::Red,
            _ => theme_tokens::FG_DEFAULT,
        };

        let bg = Color::Rgb(12, 14, 22);

        f.render_widget(Clear, area);

        let border_style = Style::default().fg(risk_color);
        let block = Block::default()
            .title(format!(" {} Permission Required ", risk_icon))
            .borders(Borders::ALL)
            .border_style(border_style)
            .style(Style::default().bg(bg));

        let inner = block.inner(area);
        f.render_widget(&block, area);

        let lines = vec![
            Line::from(vec![
                Span::styled(" Tool: ", Style::default().fg(Color::White).bg(bg)),
                Span::styled(&self.tool_name, Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD).bg(bg)),
            ]),
            Line::from(vec![
                Span::styled(" Args: ", Style::default().fg(Color::White).bg(bg)),
                Span::styled(&self.args_preview, Style::default().fg(theme_tokens::FG_DIM).bg(bg)),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled(" [y] ", Style::default().fg(Color::Green).add_modifier(Modifier::BOLD).bg(bg)),
                Span::styled("Just this  ", Style::default().fg(Color::White).bg(bg)),
                Span::styled("[a] ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD).bg(bg)),
                Span::styled("Always  ", Style::default().fg(Color::White).bg(bg)),
                Span::styled("[n] ", Style::default().fg(Color::Red).add_modifier(Modifier::BOLD).bg(bg)),
                Span::styled("Never  ", Style::default().fg(Color::White).bg(bg)),
                Span::styled("[Esc] ", Style::default().fg(Color::DarkGray).add_modifier(Modifier::BOLD).bg(bg)),
                Span::styled("Deny once", Style::default().fg(Color::White).bg(bg)),
            ]),
        ];

        let paragraph = Paragraph::new(lines)
            .style(Style::default().bg(bg))
            .wrap(Wrap { trim: true });
        f.render_widget(paragraph, inner);
    }

    pub fn desired_height() -> u16 {
        6
    }
}
