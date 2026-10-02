use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

use lazyllm_core::theme::Theme;
use lazyllm_core::mode::AgentMode;

/// Visual indicator for active multi-agent pipeline
pub struct AgentStatus {
    pub pipeline_name: String,
    pub current_step: usize,
    pub total_steps: usize,
    pub step_name: String,
    pub is_active: bool,
    pub agent_mode: AgentMode,
    pub theme: Theme,
}

impl AgentStatus {
    pub fn new(theme: Theme) -> Self {
        Self {
            pipeline_name: String::new(),
            current_step: 0,
            total_steps: 0,
            step_name: String::new(),
            is_active: false,
            agent_mode: AgentMode::None,
            theme,
        }
    }

    pub fn set_pipeline(&mut self, name: &str, total: usize) {
        self.pipeline_name = name.to_string();
        self.total_steps = total;
        self.current_step = 0;
        self.is_active = true;
    }

    pub fn update_step(&mut self, step: usize, name: &str) {
        self.current_step = step;
        self.step_name = name.to_string();
    }

    pub fn clear(&mut self) {
        self.pipeline_name.clear();
        self.current_step = 0;
        self.total_steps = 0;
        self.step_name.clear();
        self.is_active = false;
    }

    pub fn render(&self, f: &mut Frame, area: Rect) {
        if !self.is_active {
            return;
        }

        let color = match self.agent_mode {
            AgentMode::Plan => self.theme.fg_user(),
            AgentMode::Build => self.theme.success(),
            AgentMode::Explore => self.theme.warning(),
            AgentMode::None => self.theme.accent_secondary(),
            _ => Theme::to_ratatui_color(self.theme.colors.accent_primary),
        };

        let progress = if self.total_steps > 0 {
            format!("[{}/{}]", self.current_step, self.total_steps)
        } else {
            String::new()
        };

        let text = vec![
            Line::from(vec![
                Span::styled(
                    format!(" {} ", self.pipeline_name),
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    progress,
                    Style::default().fg(self.theme.fg_muted()),
                ),
                Span::styled(
                    format!(" → {}", self.step_name),
                    Style::default().fg(self.theme.foreground()),
                ),
            ]),
        ];

        f.render_widget(
            Paragraph::new(text)
                .block(Block::default().borders(Borders::NONE))
                .alignment(ratatui::layout::Alignment::Left),
            area,
        );
    }
}
