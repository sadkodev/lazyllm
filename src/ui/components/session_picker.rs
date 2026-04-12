use crate::domain::session::Session;
use crate::domain::theme::Theme;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph},
};

pub struct SessionPicker {
    pub sessions: Vec<Session>,
    pub selected_idx: usize,
    pub scroll_offset: usize,
    pub max_visible: usize,
}

impl SessionPicker {
    pub fn new() -> Self {
        Self {
            sessions: Vec::new(),
            selected_idx: 0,
            scroll_offset: 0,
            max_visible: 15,
        }
    }

    pub fn set_sessions(&mut self, sessions: Vec<Session>) {
        self.sessions = sessions;
        self.selected_idx = 0;
        self.scroll_offset = 0;
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect, theme: &Theme) {
        if area.height < 8 || area.width < 50 {
            return;
        }

        let picker_area = self.centered_rect(70, 70, area);
        let border_color = Theme::to_ratatui_color(theme.colors.border);
        f.render_widget(Clear, picker_area);

        let title = Line::from(" Sessions ")
            .style(Style::default().fg(Theme::to_ratatui_color(theme.colors.accent_primary)));

        let visible_count = (picker_area.height as usize - 4)
            .min(self.max_visible)
            .max(5);
        let visible_sessions: Vec<_> = self
            .sessions
            .iter()
            .skip(self.scroll_offset)
            .take(visible_count)
            .enumerate()
            .map(|(i, s)| {
                let idx = self.scroll_offset + i;
                let is_selected = idx == self.selected_idx;
                self.render_session_item(s, is_selected, theme)
            })
            .collect();

        let list = List::new(visible_sessions)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(border_color))
                    .title(title)
                    .title_style(
                        Style::default().fg(Theme::to_ratatui_color(theme.colors.accent_primary)),
                    ),
            )
            .highlight_style(
                Style::default()
                    .bg(Color::Rgb(40, 50, 70))
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol(">> ");

        f.render_widget(list, picker_area);

        let footer_hint =
            Paragraph::new(" ↑↓: Navigate | Enter: Switch | n: New | d: Delete | Esc: Close ")
                .style(Style::default().fg(Theme::to_ratatui_color(
                    theme.colors.inactive.unwrap_or([120, 120, 120]),
                )))
                .alignment(ratatui::layout::Alignment::Center);

        if picker_area.y + picker_area.height < area.height {
            let footer_area = Rect {
                x: picker_area.x,
                y: picker_area.y + picker_area.height,
                width: picker_area.width,
                height: 1,
            };
            f.render_widget(footer_hint, footer_area);
        }
    }

    fn render_session_item(
        &self,
        session: &Session,
        is_selected: bool,
        _theme: &Theme,
    ) -> ListItem<'_> {
        let status_icon = match session.status {
            crate::domain::session::SessionStatus::Active => "●",
            crate::domain::session::SessionStatus::Archived => "○",
            crate::domain::session::SessionStatus::Compacted => "◐",
        };

        let updated = session.updated_at.format("%m-%d %H:%M").to_string();

        let _compact_info = if session.compaction_count > 0 {
            format!(" [{}x]", session.compaction_count)
        } else {
            String::new()
        };

        let tokens_info = if session.token_count > 0 {
            format!(" ({}t)", session.token_count)
        } else {
            String::new()
        };

        let content = format!(
            "{} {:12} | {:8}{} | {} ",
            status_icon,
            &session.title[..session.title.len().min(12)],
            &session.model_name[..session.model_name.len().min(8)],
            tokens_info,
            updated,
        );

        let style = if is_selected {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::White)
        };

        ListItem::new(content).style(style)
    }

    pub fn next(&mut self) {
        if self.sessions.is_empty() {
            return;
        }
        if self.selected_idx < self.sessions.len() - 1 {
            self.selected_idx += 1;
            if self.selected_idx >= self.scroll_offset + self.max_visible {
                self.scroll_offset += 1;
            }
        }
    }

    pub fn prev(&mut self) {
        if self.selected_idx > 0 {
            self.selected_idx -= 1;
            if self.selected_idx < self.scroll_offset {
                self.scroll_offset = self.scroll_offset.saturating_sub(1);
            }
        }
    }

    pub fn get_selected(&self) -> Option<&Session> {
        self.sessions.get(self.selected_idx)
    }

    fn centered_rect(&self, percent_x: u16, percent_y: u16, r: Rect) -> Rect {
        let popup_layout = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Percentage((100 - percent_y) / 2),
                Constraint::Percentage(percent_y),
                Constraint::Percentage((100 - percent_y) / 2),
            ])
            .split(r);

        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage((100 - percent_x) / 2),
                Constraint::Percentage(percent_x),
                Constraint::Percentage((100 - percent_x) / 2),
            ])
            .split(popup_layout[1])[1]
    }
}
