//! Line storage shared by every window.
//!
//! A window never owns a `String` it re-splits on every frame. Content lives
//! in a [`LineBuffer`]: lines already split, tagged with a semantic
//! [`LineStyle`] (mapped to theme colours only when drawn), bounded in
//! lines and bytes, and addressed by *absolute* index so a view's cursor
//! stays on the same line when old lines are evicted from the front.

use std::borrow::Cow;
use std::collections::VecDeque;

use lazyllm_core::theme::Theme;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

/// What a line *is*; the theme decides what it looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineStyle {
    #[default]
    Normal,
    Muted,
    Dim,
    Accent,
    /// Model-side events (calls, answers).
    Ai,
    Success,
    Warning,
    /// Soft warnings: retries, guards, slow daemon.
    Notice,
    Error,
    /// Reasoning text.
    Thought,
    DiffAdded,
    DiffRemoved,
    DiffHunk,
    DiffMeta,
}

impl LineStyle {
    pub fn style(self, t: &Theme) -> Style {
        let base = Style::default().bg(t.popup_bg());
        match self {
            LineStyle::Normal => base.fg(t.foreground()),
            LineStyle::Muted => base.fg(t.fg_muted()),
            LineStyle::Dim => base.fg(t.fg_dim()),
            LineStyle::Accent => base.fg(t.accent_primary()).add_modifier(Modifier::BOLD),
            LineStyle::Ai => base.fg(t.fg_ai()),
            LineStyle::Success => base.fg(t.success()),
            LineStyle::Warning => base.fg(t.warning()),
            LineStyle::Notice => base.fg(t.bar_runtime()),
            LineStyle::Error => base.fg(t.error()),
            LineStyle::Thought => base.fg(t.fg_dim()).add_modifier(Modifier::ITALIC),
            LineStyle::DiffAdded => base.fg(t.diff_added()),
            LineStyle::DiffRemoved => base.fg(t.diff_removed()),
            LineStyle::DiffHunk => base.fg(t.diff_hunk()),
            LineStyle::DiffMeta => base.fg(t.diff_meta()),
        }
    }

    /// Style of one line of a unified diff.
    pub fn for_diff_line(line: &str) -> Self {
        if line.starts_with("+++") || line.starts_with("---") {
            LineStyle::DiffMeta
        } else if line.starts_with('+') {
            LineStyle::DiffAdded
        } else if line.starts_with('-') {
            LineStyle::DiffRemoved
        } else if line.starts_with("@@") {
            LineStyle::DiffHunk
        } else {
            LineStyle::Muted
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledLine {
    /// Dim prefix drawn before the text (timestamps, line numbers). Not
    /// part of what is yanked.
    pub gutter: String,
    pub text: String,
    pub style: LineStyle,
}

/// Anything a [`super::ScrollView`] can show. Indices are absolute:
/// valid ones are `start()..end()`.
pub trait LineSource {
    fn start(&self) -> usize {
        0
    }
    fn end(&self) -> usize;
    /// The line as drawn.
    fn line(&self, idx: usize, theme: &Theme) -> Line<'_>;
    /// The line as copied (no gutter, no styling).
    fn text(&self, idx: usize) -> Cow<'_, str>;

    fn is_empty(&self) -> bool {
        self.end() <= self.start()
    }

    /// Plain text of `range`, one line per row.
    fn copy_range(&self, from: usize, to_inclusive: usize) -> String {
        let from = from.max(self.start());
        let to = to_inclusive.min(self.end().saturating_sub(1));
        let mut out = String::new();
        for idx in from..=to {
            if idx > from {
                out.push('\n');
            }
            out.push_str(&self.text(idx));
        }
        out
    }
}

/// Bounded, append-mostly line store.
#[derive(Debug, Clone)]
pub struct LineBuffer {
    lines: VecDeque<StyledLine>,
    /// Absolute index of `lines[0]` (lines evicted so far).
    base: usize,
    bytes: usize,
    max_lines: usize,
    max_bytes: usize,
    /// The last line is still being streamed into (no newline seen yet).
    open: bool,
}

/// A streamed line with no newline is split once it reaches this size, so
/// one runaway line cannot defeat the byte bound.
const MAX_LINE_BYTES: usize = 4096;

impl Default for LineBuffer {
    fn default() -> Self {
        Self::new(5_000, 512 * 1024)
    }
}

impl LineBuffer {
    pub fn new(max_lines: usize, max_bytes: usize) -> Self {
        Self {
            lines: VecDeque::new(),
            base: 0,
            bytes: 0,
            max_lines: max_lines.max(1),
            max_bytes: max_bytes.max(MAX_LINE_BYTES),
            open: false,
        }
    }

    /// Buffer holding `text` as-is (help, tool output, static popups).
    pub fn from_text(text: &str, style: LineStyle) -> Self {
        let mut buf = Self::new(usize::MAX, usize::MAX);
        buf.push_text(text, style);
        buf
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Drop everything. Absolute indices keep growing, so a view pointing
    /// into the old content clamps instead of landing on unrelated lines.
    pub fn clear(&mut self) {
        self.base += self.lines.len();
        self.lines.clear();
        self.bytes = 0;
        self.open = false;
    }

    /// Append one complete line.
    pub fn push(&mut self, style: LineStyle, gutter: impl Into<String>, text: impl Into<String>) {
        let text = text.into();
        let gutter = gutter.into();
        self.open = false;
        self.bytes += text.len() + gutter.len();
        self.lines.push_back(StyledLine { gutter, text, style });
        self.evict();
    }

    /// Append `text` as complete lines (a trailing newline adds nothing).
    pub fn push_text(&mut self, text: &str, style: LineStyle) {
        for line in text.lines() {
            self.push(style, String::new(), line);
        }
    }

    /// Append streamed text: continues the open last line, and every
    /// newline starts a new one.
    pub fn push_str(&mut self, chunk: &str) {
        self.stream(chunk, LineStyle::Normal);
    }

    pub fn stream(&mut self, chunk: &str, style: LineStyle) {
        let mut parts = chunk.split('\n').peekable();
        while let Some(part) = parts.next() {
            if !self.open {
                self.lines.push_back(StyledLine { gutter: String::new(), text: String::new(), style });
                self.open = true;
            }
            let Some(last) = self.lines.back_mut() else { break };
            last.text.push_str(part);
            self.bytes += part.len();
            if last.text.len() >= MAX_LINE_BYTES {
                self.open = false;
            }
            if parts.peek().is_some() {
                self.open = false;
            }
        }
        self.evict();
    }

    pub fn get(&self, idx: usize) -> Option<&StyledLine> {
        idx.checked_sub(self.base).and_then(|i| self.lines.get(i))
    }

    pub fn iter(&self) -> impl Iterator<Item = &StyledLine> {
        self.lines.iter()
    }

    /// Whole content as plain text.
    pub fn to_text(&self) -> String {
        self.copy_range(self.start(), self.end().saturating_sub(1))
    }

    fn evict(&mut self) {
        while self.lines.len() > 1 && (self.lines.len() > self.max_lines || self.bytes > self.max_bytes) {
            if let Some(old) = self.lines.pop_front() {
                self.bytes -= old.text.len() + old.gutter.len();
                self.base += 1;
            }
        }
    }
}

impl LineSource for LineBuffer {
    fn start(&self) -> usize {
        self.base
    }

    fn end(&self) -> usize {
        self.base + self.lines.len()
    }

    fn line(&self, idx: usize, theme: &Theme) -> Line<'_> {
        let Some(l) = self.get(idx) else { return Line::default() };
        let body = Span::styled(l.text.as_str(), l.style.style(theme));
        if l.gutter.is_empty() {
            Line::from(body)
        } else {
            Line::from(vec![Span::styled(l.gutter.as_str(), LineStyle::Dim.style(theme)), body])
        }
    }

    fn text(&self, idx: usize) -> Cow<'_, str> {
        self.get(idx).map_or(Cow::Borrowed(""), |l| Cow::Borrowed(l.text.as_str()))
    }
}

/// Lines computed on the fly (summaries, status blocks).
impl LineSource for [Line<'_>] {
    fn end(&self) -> usize {
        self.len()
    }

    fn line(&self, idx: usize, _theme: &Theme) -> Line<'_> {
        self.get(idx).cloned().unwrap_or_default()
    }

    fn text(&self, idx: usize) -> Cow<'_, str> {
        Cow::Owned(
            self.get(idx)
                .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>())
                .unwrap_or_default(),
        )
    }
}

impl LineSource for Vec<Line<'_>> {
    fn end(&self) -> usize {
        self.len()
    }

    fn line(&self, idx: usize, theme: &Theme) -> Line<'_> {
        self.as_slice().line(idx, theme)
    }

    fn text(&self, idx: usize) -> Cow<'_, str> {
        self.as_slice().text(idx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaming_joins_chunks_into_lines() {
        let mut b = LineBuffer::default();
        b.push_str("hel");
        b.push_str("lo\nwor");
        b.push_str("ld\n");
        b.push_str("!");
        assert_eq!(b.to_text(), "hello\nworld\n!");
        assert_eq!(b.len(), 3);
    }

    #[test]
    fn eviction_keeps_absolute_indices() {
        let mut b = LineBuffer::new(3, usize::MAX);
        for i in 0..5 {
            b.push(LineStyle::Normal, "", format!("l{i}"));
        }
        assert_eq!((b.start(), b.end()), (2, 5));
        assert_eq!(b.text(2), "l2");
        assert_eq!(b.text(0), "");
        b.clear();
        assert_eq!((b.start(), b.end()), (5, 5));
    }

    #[test]
    fn byte_bound_holds_even_without_newlines() {
        let mut b = LineBuffer::new(usize::MAX, 8 * 1024);
        for _ in 0..10_000 {
            b.push_str("ñandú pensando ");
        }
        assert!(b.bytes() <= 8 * 1024 + MAX_LINE_BYTES);
        assert!(b.len() > 1);
    }

    #[test]
    fn copy_range_is_plain_text() {
        let mut b = LineBuffer::default();
        b.push(LineStyle::Success, "  1.2s ", "ok");
        b.push(LineStyle::Error, "  1.3s ", "bad");
        assert_eq!(b.copy_range(0, 1), "ok\nbad");
        assert_eq!(b.copy_range(1, 99), "bad");
    }
}
