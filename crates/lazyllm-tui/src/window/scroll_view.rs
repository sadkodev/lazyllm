//! The one scrolling primitive every window section uses.
//!
//! `ScrollView` holds only view state (cursor, first visible line, follow,
//! selection anchor). Content comes from a [`LineSource`] passed in at
//! render and key time, so the same view type works over a log that is
//! still growing, a computed summary or a static help text.
//!
//! Rendering is virtualised: lines are wrapped only from the first visible
//! line until the area is full, so a frame costs O(visible rows) whatever
//! the buffer holds.

use lazyllm_core::theme::Theme;
use ratatui::{
    Frame,
    layout::Rect,
    style::Modifier,
    text::Line,
    widgets::Paragraph,
};

use super::keymap::Nav;
use super::lines::LineSource;
use super::wrap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewEffect {
    /// The key moved something (redraw).
    Moved,
    /// Text to put on the clipboard.
    Yank { text: String, lines: usize },
    /// The key means nothing to the view.
    Unhandled,
}

#[derive(Debug, Clone)]
pub struct ScrollView {
    cursor: usize,
    top: usize,
    /// Keep the cursor on the newest line as lines arrive.
    follow: bool,
    anchor: Option<usize>,
    /// Rows of the last render, for page moves.
    page: usize,
}

impl ScrollView {
    /// View that starts at the bottom and tracks new lines (logs, streams).
    pub fn following() -> Self {
        Self { cursor: 0, top: 0, follow: true, anchor: None, page: 10 }
    }

    /// View that starts at the first line (documents).
    pub fn at_top() -> Self {
        Self { follow: false, ..Self::following() }
    }

    pub fn is_selecting(&self) -> bool {
        self.anchor.is_some()
    }

    pub fn is_following(&self) -> bool {
        self.follow
    }

    /// `(line, total)` for a position indicator, 1-based.
    pub fn position(&self, src: &(impl LineSource + ?Sized)) -> (usize, usize) {
        let total = src.end() - src.start();
        if total == 0 {
            return (0, 0);
        }
        (self.clamped_cursor(src) - src.start() + 1, total)
    }

    /// Index of the cursor line in `src`.
    pub fn cursor(&self, src: &(impl LineSource + ?Sized)) -> usize {
        self.clamped_cursor(src)
    }

    /// Put the cursor on line `idx` (jumps, folding): stops following and
    /// drops any selection.
    pub fn set_cursor(&mut self, idx: usize) {
        self.cursor = idx;
        self.follow = false;
        self.anchor = None;
    }

    fn clamped_cursor(&self, src: &(impl LineSource + ?Sized)) -> usize {
        if src.is_empty() {
            return src.start();
        }
        let last = src.end() - 1;
        if self.follow { last } else { self.cursor.clamp(src.start(), last) }
    }

    pub fn apply(&mut self, nav: Nav, src: &(impl LineSource + ?Sized)) -> ViewEffect {
        if src.is_empty() {
            return match nav {
                Nav::Down | Nav::Up | Nav::HalfDown | Nav::HalfUp | Nav::PageDown | Nav::PageUp | Nav::Top | Nav::Bottom => {
                    ViewEffect::Moved
                }
                _ => ViewEffect::Unhandled,
            };
        }
        let first = src.start();
        let last = src.end() - 1;
        let cur = self.clamped_cursor(src);
        let half = (self.page / 2).max(1);
        let target = match nav {
            Nav::Down => cur.saturating_add(1),
            Nav::Up => cur.saturating_sub(1),
            Nav::HalfDown => cur.saturating_add(half),
            Nav::HalfUp => cur.saturating_sub(half),
            Nav::PageDown => cur.saturating_add(self.page.max(1)),
            Nav::PageUp => cur.saturating_sub(self.page.max(1)),
            Nav::Top => first,
            Nav::Bottom => last,
            Nav::Visual => {
                self.cursor = cur;
                self.follow = false;
                self.anchor = if self.anchor.is_some() { None } else { Some(cur) };
                return ViewEffect::Moved;
            }
            Nav::Yank => {
                let (from, to) = match self.anchor.take() {
                    Some(a) => (a.min(cur), a.max(cur)),
                    None => (first, last),
                };
                let text = src.copy_range(from, to);
                return ViewEffect::Yank { text, lines: to - from + 1 };
            }
            Nav::Back if self.anchor.is_some() => {
                self.anchor = None;
                return ViewEffect::Moved;
            }
            _ => return ViewEffect::Unhandled,
        };
        let target = target.clamp(first, last);
        self.cursor = target;
        // Reaching the bottom resumes following, like `tail -f`; a
        // selection pins the view where it is.
        self.follow = target == last && self.anchor.is_none();
        ViewEffect::Moved
    }

    /// Draw `src` in `area`. `focused` shows the cursor and selection.
    pub fn render(
        &mut self,
        f: &mut Frame,
        area: Rect,
        src: &(impl LineSource + ?Sized),
        focused: bool,
        theme: &Theme,
    ) {
        let height = area.height as usize;
        let width = area.width as usize;
        self.page = height.max(1);
        if height == 0 || width == 0 || src.is_empty() {
            return;
        }
        let first = src.start();
        let cur = self.clamped_cursor(src);
        self.cursor = cur;
        let (top, skip) = self.fit_top(src, cur, height, width, theme);
        self.top = top;

        let selection = self.anchor.map(|a| (a.min(cur).max(first), a.max(cur)));
        let highlight = theme.bg_selection();
        let mut rows: Vec<Line> = Vec::with_capacity(height);
        let mut idx = self.top;
        while rows.len() < height && idx < src.end() {
            let mut wrapped = wrap::wrap(&src.line(idx, theme), width);
            let marked = focused
                && match selection {
                    Some((a, b)) => (a..=b).contains(&idx),
                    None => idx == cur,
                };
            for row in &mut wrapped {
                if marked {
                    for span in &mut row.spans {
                        span.style = span.style.bg(highlight);
                    }
                    if selection.is_some() {
                        row.style = row.style.add_modifier(Modifier::BOLD);
                    }
                    // Paint the rest of the row too.
                    row.style = row.style.bg(highlight);
                }
            }
            let room = height - rows.len();
            let skip_rows = if idx == top { skip } else { 0 };
            rows.extend(wrapped.into_iter().skip(skip_rows).take(room));
            idx += 1;
        }
        f.render_widget(Paragraph::new(rows), area);
    }

    /// First visible line and how many of its wrapped rows are scrolled
    /// off: keeps `cur` on screen, moves as little as possible, and never
    /// leaves blank rows below the last line when there is earlier content
    /// to show (the line above is then shown partly, like vim).
    fn fit_top(
        &self,
        src: &(impl LineSource + ?Sized),
        cur: usize,
        height: usize,
        width: usize,
        theme: &Theme,
    ) -> (usize, usize) {
        let first = src.start();
        let rows_of = |i: usize| wrap::height(&src.line(i, theme), width);

        // Lowest `top` that still shows `cur` entirely.
        let mut min_top = cur;
        let mut used = rows_of(cur);
        while min_top > first {
            let h = rows_of(min_top - 1);
            if used + h > height {
                break;
            }
            used += h;
            min_top -= 1;
        }
        let mut top = self.top.clamp(min_top, cur);

        // Fill the bottom: if the lines from `top` to the end do not fill
        // the area, pull earlier lines in.
        let mut used = 0;
        let mut i = top;
        while i < src.end() && used < height {
            used += rows_of(i);
            i += 1;
        }
        while used < height && top > first {
            let h = rows_of(top - 1);
            top -= 1;
            if used + h > height {
                return (top, used + h - height);
            }
            used += h;
        }
        (top, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::lines::{LineBuffer, LineStyle};
    use ratatui::{Terminal, backend::TestBackend};

    fn buf(n: usize) -> LineBuffer {
        let mut b = LineBuffer::default();
        for i in 0..n {
            b.push(LineStyle::Normal, "", format!("line {i}"));
        }
        b
    }

    fn screen(view: &mut ScrollView, src: &LineBuffer, w: u16, h: u16) -> Vec<String> {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| view.render(f, f.area(), src, true, &Theme::default())).unwrap();
        let b = term.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| b[(x, y)].symbol()).collect::<String>().trim_end().to_string())
            .collect()
    }

    #[test]
    fn following_view_shows_the_tail_and_keeps_up() {
        let mut src = buf(50);
        let mut v = ScrollView::following();
        assert_eq!(screen(&mut v, &src, 20, 3), vec!["line 47", "line 48", "line 49"]);
        src.push(LineStyle::Normal, "", "line 50");
        assert_eq!(screen(&mut v, &src, 20, 3).last().unwrap(), "line 50");
    }

    #[test]
    fn moving_up_stops_following_and_bottom_resumes() {
        let mut src = buf(50);
        let mut v = ScrollView::following();
        screen(&mut v, &src, 20, 3);
        v.apply(Nav::Up, &src);
        assert!(!v.is_following());
        src.push(LineStyle::Normal, "", "line 50");
        assert_eq!(v.position(&src), (49, 51));
        v.apply(Nav::Bottom, &src);
        assert!(v.is_following());
        v.apply(Nav::Up, &src);
        v.apply(Nav::Down, &src);
        assert!(v.is_following(), "reaching the last line follows again");
    }

    #[test]
    fn document_view_starts_at_top_and_scrolls_with_the_cursor() {
        let src = buf(50);
        let mut v = ScrollView::at_top();
        assert_eq!(screen(&mut v, &src, 20, 3)[0], "line 0");
        for _ in 0..5 {
            v.apply(Nav::Down, &src);
        }
        assert_eq!(screen(&mut v, &src, 20, 3), vec!["line 3", "line 4", "line 5"]);
        v.apply(Nav::Top, &src);
        assert_eq!(screen(&mut v, &src, 20, 3)[0], "line 0");
    }

    #[test]
    fn yank_copies_the_selection_or_everything() {
        let src = buf(5);
        let mut v = ScrollView::at_top();
        v.apply(Nav::Down, &src);
        v.apply(Nav::Visual, &src);
        v.apply(Nav::Down, &src);
        v.apply(Nav::Down, &src);
        assert_eq!(v.apply(Nav::Yank, &src), ViewEffect::Yank { text: "line 1\nline 2\nline 3".into(), lines: 3 });
        assert!(!v.is_selecting());
        match v.apply(Nav::Yank, &src) {
            ViewEffect::Yank { lines, .. } => assert_eq!(lines, 5),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn esc_leaves_selection_first() {
        let src = buf(5);
        let mut v = ScrollView::at_top();
        v.apply(Nav::Visual, &src);
        assert_eq!(v.apply(Nav::Back, &src), ViewEffect::Moved);
        assert_eq!(v.apply(Nav::Back, &src), ViewEffect::Unhandled);
    }

    #[test]
    fn long_lines_wrap_and_the_cursor_stays_visible() {
        let mut src = LineBuffer::default();
        src.push(LineStyle::Normal, "", "short");
        src.push(LineStyle::Normal, "", "a long line that wraps over rows");
        src.push(LineStyle::Normal, "", "end");
        let mut v = ScrollView::following();
        // The wrapped line above shows its last rows: no blank space.
        assert_eq!(screen(&mut v, &src, 12, 3), vec!["that wraps", "over rows", "end"]);
    }

    #[test]
    fn evicted_lines_do_not_move_the_cursor_to_other_content() {
        let mut src = LineBuffer::new(10, usize::MAX);
        for i in 0..10 {
            src.push(LineStyle::Normal, "", format!("line {i}"));
        }
        let mut v = ScrollView::at_top();
        for _ in 0..5 {
            v.apply(Nav::Down, &src);
        }
        src.push(LineStyle::Normal, "", "line 10");
        // Line 5 is still line 5 after line 0 was evicted.
        assert!(screen(&mut v, &src, 20, 2).iter().any(|r| r == "line 5"));
    }
}
