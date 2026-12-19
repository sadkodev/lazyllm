//! Agent actions (`a`): one line per tool call (tool, files touched with
//! `+N −M`, time, first line of output), folded by default. `Enter`/`o`
//! unfolds a call to show its output and diff; `+`/`-` unfold/fold all.
//! The whole session fits on a screen; only what you open takes room.

use std::collections::{HashSet, VecDeque};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use lazyllm_core::theme::Theme;
use ratatui::{Frame, layout::{Constraint, Rect}, text::{Line, Span}};

use crate::components::popup::render_empty;
use crate::window::icons;
use crate::window::keymap::nav_for;
use crate::window::lines::{LineSource, LineStyle, StyledLine};
use crate::window::scroll_view::ScrollView;
use crate::window::sections::{SectionSpec, Sections};
use crate::window::{Outcome, Pane, PaneCx, PaneKind, frame};

/// Output lines kept per call; the full output is in the session.
const MAX_OUTPUT_LINES: usize = 40;
const MAX_DIFF_LINES: usize = 120;
/// Calls kept in the log (oldest dropped first).
const MAX_ENTRIES: usize = 1_000;

/// A file a call changed, from its diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TouchedFile {
    pub path: String,
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Clone)]
pub struct ActionEntry {
    pub tool: String,
    pub ok: bool,
    pub duration_ms: u64,
    /// First non-empty output line, shortened.
    pub summary: String,
    pub files: Vec<TouchedFile>,
    /// Output and diff, shown when the entry is unfolded.
    pub body: Vec<StyledLine>,
}

/// Every tool call of the session, in order. Entries have absolute ids
/// (they survive eviction of older ones).
#[derive(Debug, Clone, Default)]
pub struct ActionLog {
    entries: VecDeque<ActionEntry>,
    base: usize,
}

impl ActionLog {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Ids of the entries kept, oldest first.
    pub fn ids(&self) -> std::ops::Range<usize> {
        self.base..self.base + self.entries.len()
    }

    pub fn get(&self, id: usize) -> Option<&ActionEntry> {
        id.checked_sub(self.base).and_then(|i| self.entries.get(i))
    }

    /// Record one tool result.
    pub fn record(&mut self, tool: &str, output: &str, is_error: bool, duration_ms: u64, diff: Option<&str>) {
        let summary: String =
            output.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").chars().take(100).collect();
        let mut body = Vec::new();
        let lines: Vec<&str> = output.lines().collect();
        for line in lines.iter().take(MAX_OUTPUT_LINES) {
            body.push(styled(LineStyle::Muted, line));
        }
        if lines.len() > MAX_OUTPUT_LINES {
            body.push(styled(LineStyle::Dim, &format!("… {} more lines", lines.len() - MAX_OUTPUT_LINES)));
        }
        let mut files = Vec::new();
        if let Some(diff) = diff.filter(|d| !d.trim().is_empty()) {
            files = touched_files(diff);
            let lines: Vec<&str> = diff.lines().collect();
            for line in lines.iter().take(MAX_DIFF_LINES) {
                body.push(styled(LineStyle::for_diff_line(line), line));
            }
            if lines.len() > MAX_DIFF_LINES {
                body.push(styled(LineStyle::Dim, &format!("… {} more diff lines (C: changes)", lines.len() - MAX_DIFF_LINES)));
            }
        }
        self.entries.push_back(ActionEntry { tool: tool.to_string(), ok: !is_error, duration_ms, summary, files, body });
        while self.entries.len() > MAX_ENTRIES {
            self.entries.pop_front();
            self.base += 1;
        }
    }
}

fn styled(style: LineStyle, text: &str) -> StyledLine {
    StyledLine { gutter: "    ".into(), text: text.to_string(), style }
}

/// Files and their `+/-` counts in a unified diff (one or several files).
fn touched_files(diff: &str) -> Vec<TouchedFile> {
    let mut files: Vec<TouchedFile> = Vec::new();
    let mut old_path: Option<&str> = None;
    for line in diff.lines() {
        if let Some(p) = line.strip_prefix("--- ") {
            old_path = Some(p.strip_prefix("a/").unwrap_or(p));
        } else if let Some(p) = line.strip_prefix("+++ ") {
            let path = if p == "/dev/null" { old_path.unwrap_or(p) } else { p.strip_prefix("b/").unwrap_or(p) };
            files.push(TouchedFile { path: path.to_string(), added: 0, removed: 0 });
        } else if let Some(f) = files.last_mut() {
            if line.starts_with('+') {
                f.added += 1;
            } else if line.starts_with('-') {
                f.removed += 1;
            }
        }
    }
    files
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Head(usize),
    Body(usize, usize),
}

impl Row {
    fn entry(self) -> usize {
        match self {
            Row::Head(e) | Row::Body(e, _) => e,
        }
    }
}

/// The log as currently unfolded.
struct Unfolded<'a> {
    log: &'a ActionLog,
    rows: &'a [Row],
    expanded: &'a HashSet<usize>,
}

impl LineSource for Unfolded<'_> {
    fn end(&self) -> usize {
        self.rows.len()
    }

    fn line(&self, idx: usize, theme: &Theme) -> Line<'_> {
        match self.rows.get(idx) {
            Some(&Row::Head(id)) => self.log.get(id).map_or_else(Line::default, |e| head_line(e, self.expanded.contains(&id), theme)),
            Some(&Row::Body(id, i)) => match self.log.get(id).and_then(|e| e.body.get(i)) {
                Some(l) => Line::from(vec![
                    Span::styled(l.gutter.as_str(), LineStyle::Dim.style(theme)),
                    Span::styled(l.text.as_str(), l.style.style(theme)),
                ]),
                None => Line::default(),
            },
            None => Line::default(),
        }
    }

    fn text(&self, idx: usize) -> std::borrow::Cow<'_, str> {
        match self.rows.get(idx) {
            Some(&Row::Head(id)) => self.log.get(id).map_or_else(|| "".into(), |e| head_text(e).into()),
            Some(&Row::Body(id, i)) => {
                self.log.get(id).and_then(|e| e.body.get(i)).map_or_else(|| "".into(), |l| l.text.as_str().into())
            }
            None => "".into(),
        }
    }
}

fn head_text(e: &ActionEntry) -> String {
    let files: Vec<String> = e.files.iter().map(|f| format!("{} +{} -{}", f.path, f.added, f.removed)).collect();
    let mark = if e.ok { "ok" } else { "error" };
    if files.is_empty() {
        format!("{} [{mark}] {}ms {}", e.tool, e.duration_ms, e.summary)
    } else {
        format!("{} [{mark}] {}ms {}", e.tool, e.duration_ms, files.join(", "))
    }
}

fn head_line<'a>(e: &'a ActionEntry, open: bool, t: &Theme) -> Line<'a> {
    let fold = if e.body.is_empty() { " " } else if open { icons::FOLD_OPEN } else { icons::FOLD_CLOSED };
    let (mark, mark_style) = if e.ok { (icons::OK, LineStyle::Success) } else { (icons::FAIL, LineStyle::Error) };
    let mut spans = vec![
        Span::styled(format!("{fold} "), LineStyle::Dim.style(t)),
        Span::styled(format!("{mark} "), mark_style.style(t)),
        Span::styled(format!("{} ", icons::tool(&e.tool)), LineStyle::Accent.style(t)),
        Span::styled(e.tool.as_str(), if e.ok { LineStyle::Normal.style(t) } else { LineStyle::Error.style(t) }),
    ];
    for f in &e.files {
        let path = std::path::Path::new(&f.path);
        spans.push(Span::styled(format!("  {} ", icons::file(path)), LineStyle::Muted.style(t)));
        spans.push(Span::styled(f.path.as_str(), LineStyle::Normal.style(t)));
        if f.added > 0 {
            spans.push(Span::styled(format!(" +{}", f.added), LineStyle::DiffAdded.style(t)));
        }
        if f.removed > 0 {
            spans.push(Span::styled(format!(" −{}", f.removed), LineStyle::DiffRemoved.style(t)));
        }
    }
    if e.duration_ms > 0 {
        spans.push(Span::styled(format!("  {}ms", e.duration_ms), LineStyle::Dim.style(t)));
    }
    if e.files.is_empty() && !e.summary.is_empty() {
        spans.push(Span::styled(format!("  {}", e.summary), LineStyle::Dim.style(t)));
    }
    Line::from(spans)
}

pub struct ActionsPane {
    sections: Sections,
    expanded: HashSet<usize>,
    rows: Vec<Row>,
}

impl Default for ActionsPane {
    fn default() -> Self {
        Self { sections: Sections::new(vec![ScrollView::following()]), expanded: HashSet::new(), rows: Vec::new() }
    }
}

impl ActionsPane {
    fn specs() -> [SectionSpec; 1] {
        [SectionSpec::new("Actions", Constraint::Min(1))]
    }

    fn rebuild(&mut self, log: &ActionLog) {
        self.expanded.retain(|id| log.get(*id).is_some());
        self.rows.clear();
        for id in log.ids() {
            self.rows.push(Row::Head(id));
            if self.expanded.contains(&id) {
                let n = log.get(id).map_or(0, |e| e.body.len());
                self.rows.extend((0..n).map(|i| Row::Body(id, i)));
            }
        }
    }

    /// Change what is unfolded, keeping the cursor on the same call.
    fn refold(&mut self, log: &ActionLog, change: impl FnOnce(&mut HashSet<usize>, Option<usize>)) {
        let src = Unfolded { log, rows: &self.rows, expanded: &self.expanded };
        let at = self.sections.view(0).cursor(&src);
        let entry = self.rows.get(at).map(|r| r.entry());
        change(&mut self.expanded, entry);
        self.rebuild(log);
        if let Some(pos) = entry.and_then(|e| self.rows.iter().position(|r| *r == Row::Head(e))) {
            self.sections.view_mut(0).set_cursor(pos);
        }
    }
}

impl Pane for ActionsPane {
    fn kind(&self) -> PaneKind {
        PaneKind::Actions
    }

    fn render(&mut self, f: &mut Frame, region: Rect, cx: &PaneCx<'_>) {
        let title = format!("{} Agent Actions · {} calls", icons::tool("delegate"), cx.actions.len());
        let hint = "j/k move · Enter unfold · +/- all · v select · y copy · q close";
        let inner = frame(f, region, &title, hint, cx.theme);
        let specs = Self::specs();
        let Some(rect) = self.sections.layout(inner, &specs)[0] else { return };
        if cx.actions.is_empty() {
            render_empty(f, rect, "No tool calls yet.", cx.theme);
            return;
        }
        self.rebuild(cx.actions);
        let src = Unfolded { log: cx.actions, rows: &self.rows, expanded: &self.expanded };
        self.sections.render_section(f, 0, rect, &specs[0], false, &src, cx.theme);
    }

    fn handle_key(&mut self, key: KeyEvent, cx: &PaneCx<'_>) -> Outcome {
        let log = cx.actions;
        self.rebuild(log);
        let plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match key.code {
            KeyCode::Char('a') if plain => return Outcome::Close,
            KeyCode::Enter | KeyCode::Char(' ' | 'o') if plain => {
                self.refold(log, |open, entry| {
                    if let Some(e) = entry
                        && !open.remove(&e)
                    {
                        open.insert(e);
                    }
                });
                return Outcome::Consumed;
            }
            KeyCode::Char('+' | '=') if plain => {
                self.refold(log, |open, _| open.extend(log.ids()));
                return Outcome::Consumed;
            }
            KeyCode::Char('-') if plain => {
                self.refold(log, |open, _| open.clear());
                return Outcome::Consumed;
            }
            _ => {}
        }
        let Some(nav) = nav_for(key) else { return Outcome::Ignored };
        let src = Unfolded { log, rows: &self.rows, expanded: &self.expanded };
        self.sections.handle(nav, &Self::specs(), &src)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::lines::LineBuffer;
    use std::fmt::Write;

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn log() -> ActionLog {
        let mut log = ActionLog::default();
        let output = (0..100).fold(String::new(), |mut s, i| {
            let _ = writeln!(s, "out {i}");
            s
        });
        log.record("read_file", "fn main() {}", false, 3, None);
        log.record("replace_in_file", &output, false, 12, Some("--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n-old\n+new"));
        log.record("write_file", "", true, 0, None);
        log
    }

    #[test]
    fn diffs_give_touched_files_and_bodies_are_capped() {
        let log = log();
        let e = log.get(1).unwrap();
        assert_eq!(e.files, vec![TouchedFile { path: "x.rs".into(), added: 1, removed: 1 }]);
        assert!(e.body.iter().any(|l| l.text == "… 60 more lines"));
        assert!(e.body.iter().any(|l| l.style == LineStyle::DiffAdded));
        let created = touched_files("--- /dev/null\n+++ b/new.py\n@@ -0,0 +1 @@\n+x\n--- a/old.py\n+++ /dev/null\n@@ -1 +0,0 @@\n-y");
        assert_eq!(created.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec!["new.py", "old.py"]);
    }

    #[test]
    fn folded_by_default_and_unfold_keeps_the_cursor_on_the_call() {
        let theme = Theme::default();
        let (activity, empty) = (crate::components::activity::ActivityLog::new(), LineBuffer::default());
        let log = log();
        let cx = PaneCx { theme: &theme, activity: &activity, actions: &log, explanation: &empty, journal: None };
        let mut pane = ActionsPane::default();
        pane.rebuild(&log);
        assert_eq!(pane.rows.len(), 3, "one row per call while folded");

        pane.handle_key(key(KeyCode::Up), &cx); // onto the replace_in_file call
        pane.handle_key(key(KeyCode::Enter), &cx);
        let body = log.get(1).unwrap().body.len();
        assert_eq!(pane.rows.len(), 3 + body);
        let src = Unfolded { log: &log, rows: &pane.rows, expanded: &pane.expanded };
        assert_eq!(pane.rows[pane.sections.view(0).cursor(&src)], Row::Head(1));

        // Enter on a body line folds its call and returns to its header.
        pane.handle_key(key(KeyCode::Down), &cx);
        pane.handle_key(key(KeyCode::Enter), &cx);
        assert_eq!(pane.rows.len(), 3);

        pane.handle_key(key(KeyCode::Char('+')), &cx);
        assert!(pane.rows.len() > 3 + body);
        pane.handle_key(key(KeyCode::Char('-')), &cx);
        assert_eq!(pane.rows.len(), 3);
        assert_eq!(pane.handle_key(key(KeyCode::Char('a')), &cx), Outcome::Close);
    }

    #[test]
    fn copying_a_folded_call_gives_its_summary() {
        let log = log();
        let mut pane = ActionsPane::default();
        pane.rebuild(&log);
        let src = Unfolded { log: &log, rows: &pane.rows, expanded: &pane.expanded };
        assert_eq!(src.text(1), "replace_in_file [ok] 12ms x.rs +1 -1");
        assert_eq!(src.text(2), "write_file [error] 0ms ");
    }
}
