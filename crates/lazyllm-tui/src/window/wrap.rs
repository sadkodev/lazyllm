//! Width-aware wrapping of styled lines.
//!
//! Only the lines a view is about to draw are wrapped, so the cost of a
//! frame depends on the window's height, never on the buffer's length.

use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

/// Split `line` into rows at most `width` cells wide. Breaks after the last
/// space that fits; a word longer than a row is cut. Styles are kept.
pub fn wrap(line: &Line<'_>, width: usize) -> Vec<Line<'static>> {
    let width = width.max(1);
    let cells: Vec<(char, Style, usize)> = line
        .spans
        .iter()
        .flat_map(|s| {
            let style = line.style.patch(s.style);
            s.content.chars().map(move |c| (c, style, c.width().unwrap_or(0)))
        })
        .collect();

    let mut rows: Vec<Line<'static>> = Vec::new();
    let mut start = 0;
    while start < cells.len() {
        let mut used = 0;
        let mut end = start;
        let mut last_space: Option<usize> = None;
        while end < cells.len() {
            let w = cells[end].2;
            if used + w > width && end > start {
                break;
            }
            if cells[end].0 == ' ' {
                last_space = Some(end);
            }
            used += w;
            end += 1;
        }
        // Prefer breaking after a space, unless the row is the last one.
        if let Some(sp) = last_space.filter(|&sp| sp > start && end < cells.len()) {
            end = sp + 1;
        }
        rows.push(to_line(&cells[start..end]));
        start = end;
    }
    if rows.is_empty() {
        rows.push(Line::default());
    }
    rows
}

/// Rows `line` takes at `width` (same rule as [`wrap`]).
pub fn height(line: &Line<'_>, width: usize) -> usize {
    let total: usize = line.spans.iter().map(|s| s.content.chars().map(|c| c.width().unwrap_or(0)).sum::<usize>()).sum();
    if total <= width.max(1) {
        return 1;
    }
    wrap(line, width).len()
}

fn to_line(cells: &[(char, Style, usize)]) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut text = String::new();
    let mut style = None;
    for &(c, s, _) in cells {
        if style != Some(s) {
            if let Some(prev) = style {
                spans.push(Span::styled(std::mem::take(&mut text), prev));
            }
            style = Some(s);
        }
        text.push(c);
    }
    if let Some(prev) = style {
        spans.push(Span::styled(text, prev));
    }
    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Color;

    fn plain(rows: &[Line]) -> Vec<String> {
        rows.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect()
    }

    #[test]
    fn breaks_at_spaces() {
        let rows = wrap(&Line::from("the quick brown fox"), 10);
        assert_eq!(plain(&rows), vec!["the quick ", "brown fox"]);
    }

    #[test]
    fn cuts_long_words_and_counts_wide_chars() {
        assert_eq!(plain(&wrap(&Line::from("abcdefghij"), 4)), vec!["abcd", "efgh", "ij"]);
        // Each CJK char is two cells wide.
        assert_eq!(plain(&wrap(&Line::from("日本語テキスト"), 6)), vec!["日本語", "テキス", "ト"]);
    }

    #[test]
    fn keeps_styles_across_rows() {
        let red = Style::default().fg(Color::Red);
        let line = Line::from(vec![Span::raw("ab "), Span::styled("cdef", red)]);
        let rows = wrap(&line, 4);
        assert_eq!(plain(&rows), vec!["ab ", "cdef"]);
        assert_eq!(rows[1].spans[0].style, red);
    }

    #[test]
    fn height_matches_wrap() {
        for text in ["", "short", "a much longer line that will need wrapping here", "x".repeat(50).as_str()] {
            let line = Line::from(text.to_string());
            assert_eq!(height(&line, 12), wrap(&line, 12).len(), "{text}");
        }
    }
}
