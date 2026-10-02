use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};

use crate::icons::*;
use lazyllm_core::config::IconConfig;
use lazyllm_core::mode::AgentMode;
use lazyllm_core::theme::Theme;

fn lerp_color(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> Color {
    Color::Rgb(
        (a.0 as f32 + (b.0 as f32 - a.0 as f32) * t) as u8,
        (a.1 as f32 + (b.1 as f32 - a.1 as f32) * t) as u8,
        (a.2 as f32 + (b.2 as f32 - a.2 as f32) * t) as u8,
    )
}

fn color_to_rgb(c: Color) -> (u8, u8, u8) {
    match c {
        Color::Rgb(r, g, b) => (r, g, b),
        Color::Cyan => (48, 181, 193),
        Color::Green => (48, 193, 145),
        Color::Yellow => (255, 255, 0),
        _ => (128, 128, 128),
    }
}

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
    pub agent_mode: lazyllm_core::mode::AgentMode,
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
    pub nvim_integration: bool,
}

impl Header {
    pub fn render(&self, f: &mut Frame, area: Rect) {
        let accent = Theme::to_ratatui_color(self.theme.colors.foreground);
        let bg = Theme::to_ratatui_color(self.theme.colors.background);

        let (mode_label, mode_color) = match self.data.agent_mode {
            AgentMode::None => ("CHAT", accent),
            AgentMode::Plan => ("PLAN", self.theme.fg_user()),
            AgentMode::Build => ("BUILD", self.theme.success()),
            AgentMode::Explore => ("EXPLORE", self.theme.warning()),
        };

        let content_height = area.height.saturating_sub(1);
        let content_area = Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: content_height,
        };

        let gradient_y = area.y + content_height;

        let main_chunks = if self.nvim_integration {
            Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Percentage(20),
                    Constraint::Percentage(50),
                    Constraint::Percentage(18),
                    Constraint::Percentage(12),
                ])
                .split(content_area)
        } else {
            Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Percentage(22),
                    Constraint::Percentage(58),
                    Constraint::Percentage(20),
                ])
                .split(content_area)
        };

        // 1. APP IDENTITY + MODE BADGE
        let app_title = vec![
            Line::from(vec![
                Span::styled(format!(" {} ", BANNER_1), Style::default().fg(accent)),
                Span::styled(
                    format!(" {} ", mode_label),
                    Style::default()
                        .fg(self.theme.background())
                        .bg(mode_color)
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![Span::styled(
                format!("  v{}", self.data.version),
                Style::default()
                    .fg(self.theme.fg_dim())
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

        let agent_value = if let Some(ref name) = self.data.active_agent {
            name.clone()
        } else {
            format!("{}", self.data.agents_count)
        };
        let agent_label = if self.data.active_agent.is_some() {
            "agent"
        } else {
            "agents"
        };
        super::widget_cell::WidgetCell::new(&self.icons.agent, agent_value, agent_label)
            .render(f, widget_chunks[0], &self.theme);
        super::widget_cell::WidgetCell::new(
            &self.icons.skill,
            format!("{}", self.data.skills_count),
            "skill",
        )
        .render(f, widget_chunks[1], &self.theme);
        super::widget_cell::WidgetCell::new(
            &self.icons.mcp,
            format!("{}", self.data.mcp_count),
            "mcp",
        )
        .render(f, widget_chunks[2], &self.theme);
        super::widget_cell::WidgetCell::new(&self.icons.model, &self.data.model, "model")
            .render(f, widget_chunks[3], &self.theme);

        if self.nvim_integration {
            // 3. NVIM CONNECTION PANEL
            let (nvim_icon, nvim_text, nvim_color) = if self.data.nvim_connected {
                (self.icons.nvim.as_str(), "NVIM", self.theme.success())
            } else {
                (self.icons.nvim.as_str(), "OFF", self.theme.error())
            };

            let nvim_lines = vec![
                Line::from(vec![
                    Span::styled(format!("{} ", nvim_icon), Style::default().fg(nvim_color)),
                    Span::styled(
                        nvim_text,
                        Style::default().fg(nvim_color).add_modifier(Modifier::BOLD),
                    ),
                ]),
                Line::from(vec![Span::styled(
                    "nvim",
                    Style::default()
                        .fg(self.theme.fg_dim())
                        .add_modifier(Modifier::DIM),
                )]),
            ];
            f.render_widget(
                Paragraph::new(nvim_lines).alignment(Alignment::Center),
                main_chunks[2],
            );

            // 4. STATUS PANEL
            let (status_icon, status_text, status_color) = match &self.data.status {
                CallStatus::Idle => (self.icons.ready.as_str(), "READY", self.theme.success()),
                CallStatus::Active => {
                    let frame = SPINNER_FRAMES[self.data.spinner_frame % SPINNER_FRAMES.len()];
                    (frame, "CALLING", self.theme.warning())
                }
                CallStatus::Error(_) => (self.icons.error.as_str(), "ERROR", self.theme.error()),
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
                        .fg(self.theme.fg_dim())
                        .add_modifier(Modifier::DIM),
                )]),
            ];
            f.render_widget(
                Paragraph::new(status_lines).alignment(Alignment::Right),
                main_chunks[3],
            );
        } else {
            // No NVIM panel — status goes in slot [2]
            let (status_icon, status_text, status_color) = match &self.data.status {
                CallStatus::Idle => (self.icons.ready.as_str(), "READY", self.theme.success()),
                CallStatus::Active => {
                    let frame = SPINNER_FRAMES[self.data.spinner_frame % SPINNER_FRAMES.len()];
                    (frame, "CALLING", self.theme.warning())
                }
                CallStatus::Error(_) => (self.icons.error.as_str(), "ERROR", self.theme.error()),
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
                        .fg(self.theme.fg_dim())
                        .add_modifier(Modifier::DIM),
                )]),
            ];
            f.render_widget(
                Paragraph::new(status_lines).alignment(Alignment::Right),
                main_chunks[2],
            );
        }

        // GRADIENT BOTTOM BORDER — mode_color → bg, left to right
        let width = area.width as usize;
        let start_rgb = color_to_rgb(mode_color);
        let end_rgb = color_to_rgb(bg);
        let steps = 8.min(width);
        let step_width = width / steps;
        let mut spans: Vec<Span> = Vec::with_capacity(steps + 1);
        for i in 0..steps {
            let t = i as f32 / (steps.saturating_sub(1)) as f32;
            let c = lerp_color(start_rgb, end_rgb, t);
            let char_count = if i < steps - 1 {
                step_width
            } else {
                width - i * step_width
            };
            spans.push(Span::styled(
                "\u{2500}".repeat(char_count),
                Style::default().fg(c),
            ));
        }
        let gradient_line = Line::from(spans);
        f.render_widget(
            Paragraph::new(gradient_line),
            Rect {
                x: area.x,
                y: gradient_y,
                width: area.width,
                height: 1,
            },
        );
    }
}
