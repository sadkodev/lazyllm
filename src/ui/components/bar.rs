use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};

use super::Mode;
use crate::domain::config::{IconConfig, LinebarConfig};
use crate::domain::theme::Theme;

pub struct StatusBar {
    pub mode: Mode,
    pub hint: String,
    pub session_id: String,
    pub pwd: String,
    pub git_branch: String,
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub theme: Theme,
    pub config: LinebarConfig,
    pub icons: IconConfig,
}

impl StatusBar {
    pub fn render(&self, f: &mut Frame, area: Rect) {
        let theme_bg = Theme::to_ratatui_color(self.theme.colors.background);
        f.render_widget(Block::default().style(Style::default().bg(theme_bg)), area);

        let main_chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(45), // Left
                Constraint::Percentage(10), // Center
                Constraint::Percentage(45), // Right
            ])
            .split(area);

        self.render_side(f, main_chunks[0], &self.config.left, true);
        self.render_center(f, main_chunks[1]);
        self.render_side(f, main_chunks[2], &self.config.right, false);
    }

    fn render_side(&self, f: &mut Frame, area: Rect, modules: &[String], is_left: bool) {
        let theme_bg = Theme::to_ratatui_color(self.theme.colors.background);
        let mut spans = Vec::new();

        let inactive_bg = self.theme.get_inactive();

        for i in 0..modules.len() {
            let current = &modules[i];
            let next = modules.get(i + 1);

            if let Some((icon, content, color)) = self.get_module_data(current) {
                let current_bg = if current == "mode" {
                    color
                } else {
                    inactive_bg
                };
                let current_fg = if current == "mode" {
                    Color::Black
                } else {
                    Theme::to_ratatui_color(self.theme.colors.foreground)
                };

                // 1. Curva inicial (Solo si es el primer elemento del grupo)
                if i == 0 {
                    spans.push(Span::styled(
                        "",
                        Style::default().fg(current_bg).bg(theme_bg),
                    ));
                }

                // 2. Icono y Contenido
                if !icon.is_empty() {
                    spans.push(Span::styled(
                        format!(" {} ", icon),
                        Style::default().fg(current_fg).bg(current_bg),
                    ));
                }
                spans.push(Span::styled(
                    format!("{} ", content),
                    Style::default().fg(current_fg).bg(current_bg),
                ));

                // 3. Separador inteligente 
                if let Some(next_mod) = next {
                    // Si hay un siguiente módulo, la curva derecha usa el color del SIGUIENTE como fondo
                    let (_, _, next_color) =
                        self.get_module_data(next_mod)
                            .unwrap_or(("", "".into(), theme_bg));
                    let next_bg = if next_mod == "mode" {
                        next_color
                    } else {
                        inactive_bg
                    };
                    spans.push(Span::styled(
                        "",
                        Style::default().fg(current_bg).bg(next_bg),
                    ));
                } else {
                    // Si es el último, cierra contra el fondo de la barra
                    spans.push(Span::styled(
                        "",
                        Style::default().fg(current_bg).bg(theme_bg),
                    ));
                }
            }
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

    fn get_module_data(&self, name: &str) -> Option<(&str, String, Color)> {
        let accent = Theme::to_ratatui_color(self.theme.colors.accent_primary);
        let accent_sec = Theme::to_ratatui_color(self.theme.colors.accent_secondary);

        match name {
            "mode" => {
                let color = match self.mode {
                    Mode::Normal => accent,
                    Mode::Insert => Theme::to_ratatui_color(self.theme.colors.success),
                    Mode::Visual => Theme::to_ratatui_color(self.theme.colors.warning),
                    Mode::Command => Theme::to_ratatui_color(self.theme.colors.error),
                };
                let s = match self.mode {
                    Mode::Normal => "NOR",
                    Mode::Insert => "INS",
                    Mode::Visual => "VIS",
                    Mode::Command => "CMD",
                };
                Some(("", s.to_string(), color))
            }
            "pwd" => Some((self.icons.ready.as_str(), self.pwd.clone(), accent_sec)),
            "git" => Some((
                self.icons.cursor.as_str(),
                self.git_branch.clone(),
                self.theme.get_highlight(),
            )),
            "tokens" => Some((
                "",
                format!("IT:{} OT:{}", self.input_tokens, self.output_tokens),
                accent_sec,
            )),
            "session" => Some((
                "",
                format!("ID:{}", &self.session_id[..6]),
                self.theme.get_inactive(),
            )),
            "runtime" => Some((" ", "rust 1.85".to_string(), Color::Rgb(255, 100, 50))),
            _ => None,
        }
    }
}
