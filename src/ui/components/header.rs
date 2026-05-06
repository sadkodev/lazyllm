use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};

use crate::domain::config::IconConfig;
use crate::domain::theme::Theme;
use crate::ui::icons::*;

#[derive(Clone)]
pub struct HeaderData {
    pub name: String,
    pub version: String,
    pub model: String,
    pub agents_count: usize,
    pub skills_count: usize,
    pub mcp_count: usize,
    pub status: CallStatus,
    pub spinner_frame: usize,
    pub nvim_connected: bool,
    pub active_agent: Option<String>,
}

#[derive(Clone, PartialEq)]
pub enum CallStatus {
    Idle,
    Active,
    Error(String),
}

pub struct Header {
    pub data: HeaderData,
    pub theme: Theme,
    pub icons: IconConfig,
}

impl Header {
    pub fn render(&self, f: &mut Frame, area: Rect) {
        let accent = Theme::to_ratatui_color(self.theme.colors.foreground);

        let main_chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(20), // App Identity
                Constraint::Percentage(55), // Widgets Panel
                Constraint::Percentage(15), // NVIM Connection
                Constraint::Percentage(10), // Status Panel
            ])
            .split(area);

        // 1. APP IDENTITY
        let app_title = vec![
            Line::from(vec![Span::styled(
                format!(" {} ", BANNER_1),
                Style::default().fg(accent),
            )]),
            Line::from(vec![Span::styled(
                format!("  v{}", self.data.version),
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::DIM),
            )]),
        ];
        f.render_widget(
            Paragraph::new(app_title).alignment(Alignment::Left),
            main_chunks[0],
        );

        // 2. WIDGETS PANEL
        let widget_chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Ratio(1, 4),
                Constraint::Ratio(1, 4),
                Constraint::Ratio(1, 4),
                Constraint::Ratio(1, 4),
            ])
            .split(main_chunks[1]);

        self.render_widget_cell(
            f,
            widget_chunks[0],
            &self.icons.agent,
            &if let Some(ref name) = self.data.active_agent { name.clone() } else { format!("{}", self.data.agents_count) },
            if self.data.active_agent.is_some() { "agent" } else { "agents" },
        );
        self.render_widget_cell(
            f,
            widget_chunks[1],
            &self.icons.skill,
            &format!("{}", self.data.skills_count),
            "skill",
        );
        self.render_widget_cell(
            f,
            widget_chunks[2],
            &self.icons.mcp,
            &format!("{}", self.data.mcp_count),
            "mcp",
        );
        self.render_widget_cell(
            f,
            widget_chunks[3],
            &self.icons.model,
            &self.data.model,
            "model",
        );

        // 3. NVIM CONNECTION PANEL
        let (nvim_icon, nvim_text, nvim_color) = if self.data.nvim_connected {
            (self.icons.nvim.as_str(), "NVIM", Color::Green)
        } else {
            (self.icons.nvim.as_str(), "OFF", Color::Red)
        };

        let nvim_lines = vec![
            Line::from(vec![
                Span::styled(
                    format!("{} ", nvim_icon),
                    Style::default().fg(nvim_color),
                ),
                Span::styled(
                    nvim_text,
                    Style::default()
                        .fg(nvim_color)
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![Span::styled(
                "nvim",
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::DIM),
            )]),
        ];
        f.render_widget(
            Paragraph::new(nvim_lines).alignment(Alignment::Center),
            main_chunks[2],
        );

        // 4. STATUS PANEL WITH SPINNER
        let (status_icon, status_text, status_color) = match &self.data.status {
            CallStatus::Idle => (self.icons.ready.as_str(), "READY", Color::Green),
            CallStatus::Active => {
                let frame = SPINNER_FRAMES[self.data.spinner_frame % SPINNER_FRAMES.len()];
                (frame, "CALLING", Color::Yellow)
            }
            CallStatus::Error(_) => (self.icons.error.as_str(), "ERROR", Color::Red),
        };

        let status_lines = vec![
            Line::from(vec![
                Span::styled(
                    format!("{} ", status_icon),
                    Style::default().fg(status_color),
                ),
                Span::styled(
                    status_text,
                    Style::default()
                        .fg(status_color)
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![Span::styled(
                "status",
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::DIM),
            )]),
        ];
        f.render_widget(
            Paragraph::new(status_lines).alignment(Alignment::Right),
            main_chunks[3],
        );
    }

    fn render_widget_cell(&self,
        f: &mut Frame,
        area: Rect,
        icon: &str,
        value: &str,
        label: &str,
    ) {
        let text = vec![
            Line::from(vec![
                Span::styled(format!("{} ", icon), Style::default().fg(Color::Gray)),
                Span::styled(value, Style::default().add_modifier(Modifier::BOLD)),
            ]),
            Line::from(vec![Span::styled(
                format!("/{}", label),
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::DIM),
            )]),
        ];
        f.render_widget(Paragraph::new(text).alignment(Alignment::Center), area);
    }
}
