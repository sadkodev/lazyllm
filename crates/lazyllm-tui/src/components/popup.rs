//! Canonical popup frame and scrollable content helper.
//!
//! All interactive popups use `PopupFrame` so they share the same border
//! colour, background, title style and sizing — all driven by the active
//! `Theme` (no hardcoded colours).

use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};

use lazyllm_core::theme::Theme;
use super::centered_rect;

/// Canonical popup frame.  All visual properties come from `&Theme`.
pub struct PopupFrame<'a> {
    title: &'a str,
    hint: Option<&'a str>,
}

impl<'a> PopupFrame<'a> {
    pub fn new(title: &'a str) -> Self {
        Self { title, hint: None }
    }

    pub fn with_hint(mut self, hint: &'a str) -> Self {
        self.hint = Some(hint);
        self
    }

    /// Render the frame and return the inner content `Rect`.
    pub fn render(&self, f: &mut Frame, outer: Rect, input_rows: u16, theme: &Theme) -> Rect {
        let max_h = outer.height.saturating_sub(input_rows);
        let pct = if outer.height > 0 {
            ((max_h as f32 / outer.height as f32) * 100.0).clamp(20.0, 60.0) as u16
        } else {
            20
        };
        let area = centered_rect(80, pct, outer);
        f.render_widget(Clear, area);

        let block = Block::default()
            .title(format!(" {} ", self.title))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.popup_border()))
            .style(Style::default().bg(theme.popup_bg()));
        let mut inner = block.inner(area);
        f.render_widget(&block, area);

        if self.hint.is_some() && inner.height > 2 {
            inner.height = inner.height.saturating_sub(1);
        }

        if let Some(hint) = self.hint {
            let hint_area = Rect {
                x: inner.x,
                y: inner.y + inner.height,
                width: inner.width,
                height: 1,
            };
            f.render_widget(
                Paragraph::new(Line::from(hint))
                    .alignment(Alignment::Center)
                    .style(Style::default().fg(theme.fg_dim()).bg(theme.popup_bg())),
                hint_area,
            );
        }

        inner
    }
}

/// Scrollable text content for popups that may overflow (Help, Secondary, Shell).
pub struct ScrollableContent {
    pub offset: usize,
}

impl ScrollableContent {
    pub fn new() -> Self {
        Self { offset: 0 }
    }

    pub fn reset(&mut self) {
        self.offset = 0;
    }

    /// Render wrapped text at the current scroll offset.
    pub fn render(f: &mut Frame, area: Rect, content: &str, offset: usize, theme: &Theme) {
        let paragraph = Paragraph::new(content)
            .scroll((offset as u16, 0))
            .wrap(Wrap { trim: true })
            .style(Style::default().fg(theme.foreground()).bg(theme.popup_bg()));
        f.render_widget(paragraph, area);
    }

    /// Handle a key for scrolling. Returns `true` if the key was consumed.
    pub fn handle_key(offset: &mut usize, code: crossterm::event::KeyCode, visible: usize, total: usize) -> bool {
        use crossterm::event::KeyCode;
        match code {
            KeyCode::Down | KeyCode::Char('j') => {
                if *offset + visible < total { *offset += 1; }
                true
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if *offset > 0 { *offset -= 1; }
                true
            }
            KeyCode::PageDown => {
                *offset = (*offset + visible).min(total.saturating_sub(visible));
                true
            }
            KeyCode::PageUp => {
                *offset = offset.saturating_sub(visible);
                true
            }
            KeyCode::Char('g') => { *offset = 0; true }
            KeyCode::Char('G') => { *offset = total.saturating_sub(visible); true }
            _ => false,
        }
    }
}

impl Default for ScrollableContent {
    fn default() -> Self { Self::new() }
}
