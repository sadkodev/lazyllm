//! Agent actions (`a`): every tool result of the session with its output
//! and diff, newest at the bottom.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{Frame, layout::{Constraint, Rect}};

use crate::components::popup::render_empty;
use crate::window::keymap::{self, nav_for};
use crate::window::lines::{LineBuffer, LineStyle};
use crate::window::scroll_view::ScrollView;
use crate::window::sections::{SectionSpec, Sections};
use crate::window::{Outcome, Pane, PaneCx, PaneKind, frame};

/// Output lines kept per tool result; the full output is in the session.
const MAX_OUTPUT_LINES: usize = 40;
const MAX_DIFF_LINES: usize = 80;

/// Append one tool result to the actions log.
pub fn record_tool_result(
    log: &mut LineBuffer,
    tool: &str,
    output: &str,
    is_error: bool,
    duration_ms: u64,
    diff: Option<&str>,
) {
    let (mark, style) = if is_error { ("✗", LineStyle::Error) } else { ("✓", LineStyle::Accent) };
    let time = if duration_ms > 0 { format!(" · {duration_ms}ms") } else { String::new() };
    if !log.is_empty() {
        log.push(LineStyle::Dim, "", "");
    }
    log.push(style, "", format!("{mark} {tool}{time}"));

    let lines: Vec<&str> = output.lines().collect();
    for line in lines.iter().take(MAX_OUTPUT_LINES) {
        log.push(LineStyle::Muted, "  ", *line);
    }
    if lines.len() > MAX_OUTPUT_LINES {
        log.push(LineStyle::Dim, "  ", format!("… {} more lines", lines.len() - MAX_OUTPUT_LINES));
    }

    if let Some(diff) = diff.filter(|d| !d.trim().is_empty()) {
        let lines: Vec<&str> = diff.lines().collect();
        for line in lines.iter().take(MAX_DIFF_LINES) {
            log.push(LineStyle::for_diff_line(line), "  ", *line);
        }
        if lines.len() > MAX_DIFF_LINES {
            log.push(LineStyle::Dim, "  ", format!("… {} more diff lines", lines.len() - MAX_DIFF_LINES));
        }
    }
}

pub struct ActionsPane {
    sections: Sections,
}

impl Default for ActionsPane {
    fn default() -> Self {
        Self { sections: Sections::new(vec![ScrollView::following()]) }
    }
}

impl ActionsPane {
    fn specs() -> [SectionSpec; 1] {
        [SectionSpec::new("Actions", Constraint::Min(1))]
    }
}

impl Pane for ActionsPane {
    fn kind(&self) -> PaneKind {
        PaneKind::Actions
    }

    fn render(&mut self, f: &mut Frame, region: Rect, cx: &PaneCx<'_>) {
        let inner = frame(f, region, "Agent Actions", keymap::HINT_SINGLE, cx.theme);
        let specs = Self::specs();
        let Some(rect) = self.sections.layout(inner, &specs)[0] else { return };
        if cx.actions.is_empty() {
            render_empty(f, rect, "No tool calls yet.", cx.theme);
            return;
        }
        self.sections.render_section(f, 0, rect, &specs[0], false, cx.actions, cx.theme);
    }

    fn handle_key(&mut self, key: KeyEvent, cx: &PaneCx<'_>) -> Outcome {
        if key.code == KeyCode::Char('a') {
            return Outcome::Close;
        }
        let Some(nav) = nav_for(key) else { return Outcome::Ignored };
        self.sections.handle(nav, &Self::specs(), cx.actions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::lines::LineSource;
    use std::fmt::Write;

    #[test]
    fn diff_lines_are_styled_and_output_is_capped() {
        let mut log = LineBuffer::default();
        let output = (0..100).fold(String::new(), |mut s, i| {
            let _ = writeln!(s, "out {i}");
            s
        });
        record_tool_result(&mut log, "edit_file", &output, false, 12, Some("--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new"));
        let styles: Vec<LineStyle> = log.iter().map(|l| l.style).collect();
        assert_eq!(styles[0], LineStyle::Accent);
        assert!(log.iter().any(|l| l.text == "… 60 more lines"));
        assert!(styles.contains(&LineStyle::DiffAdded));
        assert!(styles.contains(&LineStyle::DiffRemoved));
        assert!(styles.contains(&LineStyle::DiffHunk));
        assert_eq!(log.text(log.start()), "✓ edit_file · 12ms");
    }
}
