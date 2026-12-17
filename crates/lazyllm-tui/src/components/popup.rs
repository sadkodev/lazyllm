//! Shared UI kit for overlays: popup frame, sizing, styles and a selectable
//! list.
//!
//! Every popup, picker and menu goes through these pieces so they share the
//! same border, title, hint placement, selection highlight and spacing. All
//! colours come from the active `Theme`; nothing here hardcodes a colour.

use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, BorderType, Borders, Clear, HighlightSpacing, List, ListItem, ListState, Paragraph,
        Wrap,
    },
};

use lazyllm_core::theme::Theme;

/// Canonical styles. Use these instead of composing ad-hoc `Style`s so every
/// overlay highlights, dims and accents the same way.
pub mod style {
    use super::*;

    /// Regular popup text.
    pub fn base(t: &Theme) -> Style {
        Style::default().fg(t.foreground()).bg(t.popup_bg())
    }

    /// Secondary text (descriptions, metadata).
    pub fn muted(t: &Theme) -> Style {
        Style::default().fg(t.fg_muted()).bg(t.popup_bg())
    }

    /// Tertiary text (hints, separators, empty states).
    pub fn dim(t: &Theme) -> Style {
        Style::default().fg(t.fg_dim()).bg(t.popup_bg())
    }

    /// Emphasised text (keys, titles, active tabs).
    pub fn accent(t: &Theme) -> Style {
        Style::default()
            .fg(t.accent_primary())
            .bg(t.popup_bg())
            .add_modifier(Modifier::BOLD)
    }

    /// Selected row in the focused list.
    pub fn selected(t: &Theme) -> Style {
        Style::default()
            .fg(t.fg_bold())
            .bg(t.bg_selection())
            .add_modifier(Modifier::BOLD)
    }

    /// Selected row in a list that does not have focus (e.g. the provider
    /// column while browsing models).
    pub fn selected_unfocused(t: &Theme) -> Style {
        Style::default()
            .fg(t.fg_bold())
            .bg(t.popup_bg())
            .add_modifier(Modifier::BOLD)
    }

    /// Thin separator between columns/sections.
    pub fn border(t: &Theme) -> Style {
        Style::default().fg(t.popup_border()).bg(t.popup_bg())
    }
}

/// Popup size class. Sizes are expressed in cells with min/max bounds, so a
/// confirmation stays compact on a wide terminal and a list never collapses
/// on a narrow one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupSize {
    /// Confirmations and short prompts; height fits the content.
    Small,
    /// Pickers and menus.
    Medium,
    /// Long scrollable text (help, explanations, shell output).
    Large,
}

impl PopupSize {
    /// Outer rect for this size, centred in `region`. `content_rows` is the
    /// number of inner rows the caller wants: `Small` always fits it,
    /// `Medium` fits it within its bounds (so short lists stay short),
    /// `Large` ignores it.
    pub fn rect(self, region: Rect, content_rows: Option<u16>) -> Rect {
        let (w, h) = match self {
            PopupSize::Small => (
                clamp_cells(region.width * 6 / 10, 40, 64),
                content_rows.unwrap_or(3).saturating_add(2),
            ),
            PopupSize::Medium => {
                let max_h = clamp_cells(region.height * 8 / 10, 10, 24);
                (
                    clamp_cells(region.width * 7 / 10, 50, 100),
                    content_rows.map_or(max_h, |r| r.saturating_add(2).clamp(6, max_h)),
                )
            }
            PopupSize::Large => (region.width * 88 / 100, region.height * 9 / 10),
        };
        let w = w.min(region.width);
        let h = h.min(region.height);
        Rect {
            x: region.x + (region.width - w) / 2,
            y: region.y + (region.height - h) / 2,
            width: w,
            height: h,
        }
    }
}

fn clamp_cells(v: u16, min: u16, max: u16) -> u16 {
    v.clamp(min, max)
}

/// Hint to show on the bottom border of a popup `width` cells wide: the full
/// hint if it fits, else just the close key, else nothing — never a hint cut
/// in the middle.
fn fit_hint(hint: Option<&str>, width: u16) -> Option<&str> {
    use unicode_width::UnicodeWidthStr;
    const SHORT: &str = "Esc close";
    let hint = hint?.trim();
    let room = (width as usize).saturating_sub(4); // corners + padding spaces
    if hint.width() <= room {
        Some(hint)
    } else if SHORT.width() <= room {
        Some(SHORT)
    } else {
        None
    }
}

/// Canonical popup frame: rounded border, accent title on the top edge and
/// key hints on the bottom edge (so hints never steal a content row).
pub struct PopupFrame<'a> {
    title: &'a str,
    hint: Option<&'a str>,
    size: PopupSize,
    content_rows: Option<u16>,
}

impl<'a> PopupFrame<'a> {
    pub fn new(title: &'a str) -> Self {
        Self { title, hint: None, size: PopupSize::Medium, content_rows: None }
    }

    pub fn with_hint(mut self, hint: &'a str) -> Self {
        self.hint = Some(hint);
        self
    }

    pub fn size(mut self, size: PopupSize) -> Self {
        self.size = size;
        self
    }

    /// Inner rows the content needs (see [`PopupSize::rect`]).
    pub fn content_rows(mut self, rows: u16) -> Self {
        self.content_rows = Some(rows);
        self
    }

    /// Render the frame inside `region` (the area overlays may cover) and
    /// return the inner content `Rect`.
    pub fn render(&self, f: &mut Frame, region: Rect, theme: &Theme) -> Rect {
        let area = self.size.rect(region, self.content_rows);
        f.render_widget(Clear, area);

        let mut block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(style::border(theme))
            .style(style::base(theme))
            .title(Line::from(Span::styled(format!(" {} ", self.title), style::accent(theme))));
        if let Some(hint) = fit_hint(self.hint, area.width) {
            block = block.title_bottom(
                Line::from(Span::styled(format!(" {} ", hint), style::dim(theme)))
                    .alignment(Alignment::Right),
            );
        }
        let inner = block.inner(area);
        f.render_widget(block, area);

        // One column of breathing room on each side.
        Rect {
            x: inner.x + 1,
            width: inner.width.saturating_sub(2),
            ..inner
        }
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
            .scroll((offset.min(u16::MAX as usize) as u16, 0))
            .wrap(Wrap { trim: false })
            .style(style::base(theme));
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

/// Selectable list used by every picker/menu: same cursor glyph, same
/// selection highlight, and the selected row is always kept in view. Only
/// the visible rows are turned into widgets.
pub struct SelectList<'a> {
    rows: Vec<Line<'a>>,
    selected: Option<usize>,
    focused: bool,
}

impl<'a> SelectList<'a> {
    pub fn new(rows: Vec<Line<'a>>) -> Self {
        Self { rows, selected: None, focused: true }
    }

    pub fn selected(mut self, idx: Option<usize>) -> Self {
        self.selected = idx;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// First row to show so that `selected` is visible in `height` rows.
    pub fn window_start(selected: Option<usize>, len: usize, height: usize) -> usize {
        match selected {
            Some(sel) if height > 0 && sel < len => sel.saturating_sub(height - 1),
            _ => 0,
        }
    }

    pub fn render(self, f: &mut Frame, area: Rect, theme: &Theme) {
        let height = area.height as usize;
        let start = Self::window_start(self.selected, self.rows.len(), height);
        let items: Vec<ListItem> = self
            .rows
            .into_iter()
            .skip(start)
            .take(height)
            .map(ListItem::new)
            .collect();

        let highlight = if self.focused {
            style::selected(theme)
        } else {
            style::selected_unfocused(theme)
        };
        let list = List::new(items)
            .style(style::base(theme))
            .highlight_style(highlight)
            .highlight_symbol(crate::icons::ICON_CURSOR)
            .highlight_spacing(HighlightSpacing::Always);

        let mut state = ListState::default();
        state.select(self.selected.map(|s| s - start.min(s)));
        f.render_stateful_widget(list, area, &mut state);
    }
}

/// Centered one-line message for empty lists.
pub fn render_empty(f: &mut Frame, area: Rect, text: &str, theme: &Theme) {
    if area.height == 0 {
        return;
    }
    let y = area.y + area.height / 2;
    f.render_widget(
        Paragraph::new(text).alignment(Alignment::Center).style(style::dim(theme)),
        Rect { y, height: 1, ..area },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(w: u16, h: u16) -> Rect {
        Rect { x: 0, y: 0, width: w, height: h }
    }

    #[test]
    fn small_popup_fits_content_and_stays_compact() {
        let r = PopupSize::Small.rect(region(200, 50), Some(3));
        assert_eq!(r.height, 5);
        assert_eq!(r.width, 64);
        assert_eq!(r.x, (200 - 64) / 2);
    }

    #[test]
    fn popups_never_exceed_region() {
        for size in [PopupSize::Small, PopupSize::Medium, PopupSize::Large] {
            let reg = Rect { x: 0, y: 3, width: 30, height: 8 };
            let r = size.rect(reg, Some(40));
            assert!(r.width <= reg.width && r.height <= reg.height, "{size:?} {r:?}");
            assert!(r.y >= reg.y && r.bottom() <= reg.bottom());
        }
    }

    #[test]
    fn medium_popup_is_bounded_and_fits_short_content() {
        let r = PopupSize::Medium.rect(region(300, 100), None);
        assert_eq!(r.width, 100);
        assert_eq!(r.height, 24);
        assert_eq!(PopupSize::Medium.rect(region(300, 100), Some(2)).height, 6);
        assert_eq!(PopupSize::Medium.rect(region(300, 100), Some(10)).height, 12);
        assert_eq!(PopupSize::Medium.rect(region(300, 100), Some(500)).height, 24);
    }

    #[test]
    fn hint_is_shortened_instead_of_cut() {
        let long = "j/k move · Enter select · Esc close";
        assert_eq!(fit_hint(Some(long), 80), Some(long));
        assert_eq!(fit_hint(Some(long), 20), Some("Esc close"));
        assert_eq!(fit_hint(Some(long), 8), None);
        assert_eq!(fit_hint(None, 80), None);
    }

    #[test]
    fn window_keeps_selection_visible() {
        assert_eq!(SelectList::window_start(Some(0), 50, 10), 0);
        assert_eq!(SelectList::window_start(Some(9), 50, 10), 0);
        assert_eq!(SelectList::window_start(Some(10), 50, 10), 1);
        assert_eq!(SelectList::window_start(Some(49), 50, 10), 40);
        assert_eq!(SelectList::window_start(None, 50, 10), 0);
        assert_eq!(SelectList::window_start(Some(3), 50, 0), 0);
    }
}
