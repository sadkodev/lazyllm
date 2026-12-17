use lazyllm_core::session::Session;
use lazyllm_core::theme::Theme;

use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
};

use super::popup::{PopupFrame, PopupSize, SelectList, render_empty, style};

/// First `max` characters of `s` (char-safe; titles may be non-ASCII).
fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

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

    pub fn render(&mut self, f: &mut Frame, region: Rect, theme: &Theme) {
        let inner = PopupFrame::new("Sessions")
            .size(PopupSize::Medium)
            .content_rows(self.sessions.len().max(3) as u16)
            .with_hint("j/k move · Enter switch · n new · d delete · Esc close")
            .render(f, region, theme);

        if self.sessions.is_empty() {
            render_empty(f, inner, "No saved sessions — press n to start one", theme);
            return;
        }

        // Keep keyboard paging in sync with what actually fits.
        self.max_visible = (inner.height as usize).max(1);

        let rows: Vec<Line> = self.sessions.iter().map(|s| Self::session_row(s, theme)).collect();
        SelectList::new(rows)
            .selected(Some(self.selected_idx))
            .render(f, inner, theme);
    }

    fn session_row(session: &Session, theme: &Theme) -> Line<'static> {
        let status_icon = match session.status {
            lazyllm_core::session::SessionStatus::Active => crate::icons::ICON_SESSION_ACTIVE,
            lazyllm_core::session::SessionStatus::Archived => crate::icons::ICON_SESSION_ARCHIVED,
            lazyllm_core::session::SessionStatus::Compacted => crate::icons::ICON_SESSION_COMPACTED,
        };
        let type_tag = if session.session_type == "chat" { "chat" } else { "code" };
        let tokens = if session.token_count > 0 {
            format!("  {}t", session.token_count)
        } else {
            String::new()
        };

        Line::from(vec![
            Span::raw(format!("{} ", status_icon)),
            Span::raw(format!("{:<28}", truncate_chars(&session.title, 28))),
            Span::styled(format!(" {:<4} ", type_tag), style::accent(theme)),
            Span::styled(
                format!(
                    " {:<18}{}  {}",
                    truncate_chars(&session.model_name, 18),
                    tokens,
                    session.updated_at.format("%m-%d %H:%M"),
                ),
                style::dim(theme),
            ),
        ])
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
}
