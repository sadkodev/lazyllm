//! Changes (`C`): every file the agent changed this session, from the
//! session journal. Left: one row per file with its status and `+N −M`.
//! Right: that file's changes, one block per tool call, with line numbers.
//!
//! Keys (besides the shared window keys):
//! - `J`/`K` or `]f`/`[f`: next / previous file (from either side)
//! - `n`/`N` or `]c`/`[c`: next / previous hunk
//! - `Enter` on the list: jump to the diff
//!
//! The model is built incrementally: the pane keeps a journal `Cursor` and
//! folds in only new events, so opening it on a long session costs one pass
//! and every later frame costs only what changed.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use lazyllm_core::journal::{CallId, Cursor, DiffLine, EventKind, FileChange, Journal, JournalEvent};
use lazyllm_core::theme::Theme;
use ratatui::{Frame, layout::{Constraint, Rect}, text::{Line, Span}};
use unicode_width::UnicodeWidthStr;

use crate::components::popup::render_empty;
use crate::window::icons;
use crate::window::keymap::nav_for;
use crate::window::lines::{LineBuffer, LineSource, LineStyle};
use crate::window::scroll_view::ScrollView;
use crate::window::sections::{SectionSpec, Sections};
use crate::window::{Outcome, Pane, PaneCx, PaneKind, frame};

const LIST: usize = 0;
const DIFF: usize = 1;

/// One changed file and every change made to it, oldest first.
#[derive(Debug, Clone)]
struct FileEntry {
    path: PathBuf,
    added: u32,
    removed: u32,
    /// The session created it (its first change had no "before").
    created: bool,
    /// Its latest change deleted it.
    deleted: bool,
    edits: Vec<Arc<JournalEvent>>,
}

/// Files changed in the session, folded from the journal.
#[derive(Debug, Default)]
struct Model {
    files: Vec<FileEntry>,
    index: HashMap<PathBuf, usize>,
    /// Tool and sub-agent of each call, to label changes.
    calls: HashMap<CallId, (String, Option<u8>)>,
    cursor: Cursor,
    added: u32,
    removed: u32,
}

impl Model {
    /// Fold in what the journal added since last time. Returns whether
    /// anything changed.
    fn sync(&mut self, journal: &Journal) -> bool {
        let delta = journal.since(self.cursor);
        if delta.reset {
            *self = Self::default();
        }
        self.cursor = delta.cursor;
        let changed = delta.reset || !delta.events.is_empty();
        for event in delta.events {
            match &event.kind {
                EventKind::ToolStarted { call, tool, agent, .. } => {
                    self.calls.insert(*call, (tool.clone(), *agent));
                }
                EventKind::FileChanged { change, .. } => {
                    let i = *self.index.entry(change.path.clone()).or_insert_with(|| {
                        self.files.push(FileEntry {
                            path: change.path.clone(),
                            added: 0,
                            removed: 0,
                            created: change.is_created(),
                            deleted: false,
                            edits: Vec::new(),
                        });
                        self.files.len() - 1
                    });
                    let file = &mut self.files[i];
                    file.added += change.added;
                    file.removed += change.removed;
                    file.deleted = change.is_deleted();
                    self.added += change.added;
                    self.removed += change.removed;
                    file.edits.push(Arc::clone(&event));
                }
                _ => {}
            }
        }
        changed
    }
}

pub struct ChangesPane {
    sections: Sections,
    model: Model,
    /// Rendered diff of the selected file, and where its hunks start.
    diff: LineBuffer,
    hunks: Vec<usize>,
    /// (file, edits, journal generation) the diff was built for.
    diff_key: Option<(usize, usize, u64)>,
    /// List width at the last render (rows are fitted to it).
    list_width: usize,
    /// First key of `]c`, `[f`, …
    pending: Option<char>,
}

impl Default for ChangesPane {
    fn default() -> Self {
        Self {
            sections: Sections::new(vec![ScrollView::at_top(), ScrollView::at_top()]).horizontal(),
            model: Model::default(),
            diff: LineBuffer::new(usize::MAX, usize::MAX),
            hunks: Vec::new(),
            diff_key: None,
            list_width: 40,
            pending: None,
        }
    }
}

impl ChangesPane {
    fn specs() -> [SectionSpec; 2] {
        [SectionSpec::new("Files", Constraint::Percentage(34)), SectionSpec::new("Diff", Constraint::Min(20))]
    }

    fn selected(&self) -> usize {
        let n = self.model.files.len();
        if n == 0 {
            return 0;
        }
        // The list view's cursor is the selection.
        let probe: Vec<Line> = vec![Line::default(); n];
        self.sections.view(LIST).cursor(&probe)
    }

    /// Bring the model up to date and rebuild the diff if its file changed.
    fn refresh(&mut self, journal: &Journal) {
        self.model.sync(journal);
        let sel = self.selected();
        let key = self.model.files.get(sel).map(|f| (sel, f.edits.len(), self.model.cursor.generation));
        if key != self.diff_key {
            let same_file = matches!((key, self.diff_key), (Some((a, _, g1)), Some((b, _, g2))) if a == b && g1 == g2);
            self.build_diff(sel);
            self.diff_key = key;
            if !same_file {
                self.sections.view_mut(DIFF).set_cursor(self.diff.start());
            }
        }
    }

    fn build_diff(&mut self, sel: usize) {
        self.diff.clear();
        self.hunks.clear();
        let Some(file) = self.model.files.get(sel) else { return };
        let n = file.edits.len();
        self.diff.push(
            LineStyle::Accent,
            "",
            format!("{} {}  +{} −{}  ·  {n} change{}", icons::file(&file.path), file.path.display(), file.added, file.removed, if n == 1 { "" } else { "s" }),
        );
        for (k, event) in file.edits.iter().enumerate() {
            let EventKind::FileChanged { change, call, .. } = &event.kind else { continue };
            let (tool, agent) = self.model.calls.get(call).cloned().unwrap_or_else(|| ("?".into(), None));
            let time = chrono::DateTime::from_timestamp_millis(event.at_ms)
                .map(|t| t.with_timezone(&chrono::Local).format("%H:%M:%S").to_string())
                .unwrap_or_default();
            let mut head = format!(
                "{} change {}/{n} · {} {tool} · {} {time}",
                icons::EDIT,
                k + 1,
                icons::tool(&tool),
                icons::CLOCK
            );
            if let Some(a) = agent {
                let _ = write!(head, " · {} sub-agent {a}", icons::SUBAGENT);
            }
            if change.is_created() {
                let _ = write!(head, " · {} created", icons::FILE_ADDED);
            } else if change.is_deleted() {
                let _ = write!(head, " · {} deleted", icons::FILE_DELETED);
            }
            self.diff.push(LineStyle::Dim, "", "");
            self.diff.push(LineStyle::Muted, "", head);
            push_change(&mut self.diff, &mut self.hunks, change);
        }
    }

    fn list_lines(&self, width: usize, theme: &Theme) -> Vec<Line<'static>> {
        self.model.files.iter().map(|f| file_row(f, width, theme)).collect()
    }

    fn select(&mut self, idx: usize) {
        if !self.model.files.is_empty() {
            let idx = idx.min(self.model.files.len() - 1);
            self.sections.view_mut(LIST).set_cursor(idx);
        }
    }

    fn jump_hunk(&mut self, forward: bool) {
        let at = self.sections.view(DIFF).cursor(&self.diff);
        let target = if forward {
            self.hunks.iter().copied().find(|&h| h > at)
        } else {
            self.hunks.iter().rev().copied().find(|&h| h < at)
        };
        if let Some(h) = target {
            self.sections.view_mut(DIFF).set_cursor(h);
        }
    }
}

/// Unified hunks with old/new line numbers in the gutter.
fn push_change(buf: &mut LineBuffer, hunks: &mut Vec<usize>, change: &FileChange) {
    if change.binary {
        buf.push(LineStyle::Dim, "", "binary file changed");
        return;
    }
    for h in &change.hunks {
        hunks.push(buf.end());
        buf.push(
            LineStyle::DiffHunk,
            "",
            format!("{} @@ -{},{} +{},{} @@", icons::HUNK, h.old_start, h.old_len, h.new_start, h.new_len),
        );
        let (mut old, mut new) = (h.old_start, h.new_start);
        for line in &h.lines {
            let (gutter, style, text) = match line {
                DiffLine::Context(t) => {
                    let g = format!("{old:>5} {new:>5} │ ");
                    old += 1;
                    new += 1;
                    (g, LineStyle::Normal, format!(" {t}"))
                }
                DiffLine::Removed(t) => {
                    let g = format!("{old:>5}       │ ");
                    old += 1;
                    (g, LineStyle::DiffRemoved, format!("-{t}"))
                }
                DiffLine::Added(t) => {
                    let g = format!("      {new:>5} │ ");
                    new += 1;
                    (g, LineStyle::DiffAdded, format!("+{t}"))
                }
            };
            buf.push(style, gutter, text);
        }
    }
    if change.truncated {
        buf.push(LineStyle::Dim, "", "… diff truncated");
    }
}

/// `▍ icon name  dir/            +12 −3 ×2`, fitted to `width`.
fn file_row(f: &FileEntry, width: usize, t: &Theme) -> Line<'static> {
    let (status, status_style) = if f.deleted {
        (icons::FILE_DELETED, LineStyle::Error)
    } else if f.created {
        (icons::FILE_ADDED, LineStyle::Success)
    } else {
        (icons::FILE_MODIFIED, LineStyle::Warning)
    };
    let name = f.path.file_name().map_or_else(|| f.path.display().to_string(), |n| n.to_string_lossy().into_owned());
    let folder = f.path.parent().map(|p| p.display().to_string()).filter(|d| !d.is_empty()).unwrap_or_default();
    let mut counts = Vec::new();
    if f.added > 0 {
        counts.push((format!("+{}", f.added), LineStyle::DiffAdded));
    }
    if f.removed > 0 {
        counts.push((format!("−{}", f.removed), LineStyle::DiffRemoved));
    }
    if f.edits.len() > 1 {
        counts.push((format!("×{}", f.edits.len()), LineStyle::Dim));
    }
    let counts_text = counts.iter().map(|(s, _)| s.as_str()).collect::<Vec<_>>().join(" ");

    let left = format!("{status} {} {name}", icons::file(&f.path));
    let used = left.width() + 1 + counts_text.width();
    let room = width.saturating_sub(used + 1);
    let folder = fit_left(&folder, room);
    let pad = width.saturating_sub(used + folder.width() + usize::from(!folder.is_empty())).max(1);

    let mut spans = vec![
        Span::styled(format!("{status} "), status_style.style(t)),
        Span::styled(format!("{} ", icons::file(&f.path)), LineStyle::Muted.style(t)),
        Span::styled(name, LineStyle::Normal.style(t)),
    ];
    if !folder.is_empty() {
        spans.push(Span::styled(format!(" {folder}"), LineStyle::Dim.style(t)));
    }
    spans.push(Span::raw(" ".repeat(pad)));
    for (i, (s, style)) in counts.into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw(" "));
        }
        spans.push(Span::styled(s, style.style(t)));
    }
    Line::from(spans)
}

/// Keep the end of `s` within `room` cells (`…/src/window`).
fn fit_left(s: &str, room: usize) -> String {
    if s.width() <= room {
        return s.to_string();
    }
    if room < 2 {
        return String::new();
    }
    let mut out: Vec<char> = Vec::new();
    let mut used = 1;
    for c in s.chars().rev() {
        let w = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if used + w > room {
            break;
        }
        used += w;
        out.push(c);
    }
    out.push('…');
    out.into_iter().rev().collect()
}

impl Pane for ChangesPane {
    fn kind(&self) -> PaneKind {
        PaneKind::Changes
    }

    fn render(&mut self, f: &mut Frame, region: Rect, cx: &PaneCx<'_>) {
        let Some(journal) = cx.journal else {
            let inner = frame(f, region, "Changes", "q close", cx.theme);
            render_empty(f, inner, "The session journal is not available.", cx.theme);
            return;
        };
        self.refresh(journal);
        let m = &self.model;
        let title = format!(
            "{} Changes · {} file{} · +{} −{}",
            icons::CHANGES,
            m.files.len(),
            if m.files.len() == 1 { "" } else { "s" },
            m.added,
            m.removed
        );
        let hint = "J/K file · n/N hunk · Tab side · z zoom · y copy · q close";
        let inner = frame(f, region, &title, hint, cx.theme);
        if m.files.is_empty() {
            render_empty(f, inner, "No file changes in this session yet.", cx.theme);
            return;
        }
        let specs = Self::specs();
        let rects = self.sections.layout(inner, &specs);
        self.sections.separators(f, &rects, cx.theme);
        let titled = self.sections.titled(&specs);
        if let Some(rect) = rects[LIST] {
            self.list_width = rect.width as usize;
            let list = self.list_lines(self.list_width, cx.theme);
            self.sections.render_section(f, LIST, rect, &specs[LIST], titled, &list, cx.theme);
            // Moving through the list changes the selected file.
            let key = self.model.files.get(self.selected()).map(|f| f.path.clone());
            let built = self.diff_key.and_then(|(i, _, _)| self.model.files.get(i)).map(|f| f.path.clone());
            if key != built {
                self.refresh(journal);
            }
        }
        if let Some(rect) = rects[DIFF] {
            self.sections.render_section(f, DIFF, rect, &specs[DIFF], titled, &self.diff, cx.theme);
        }
    }

    fn handle_key(&mut self, key: KeyEvent, cx: &PaneCx<'_>) -> Outcome {
        let Some(journal) = cx.journal else {
            return if matches!(key.code, KeyCode::Esc | KeyCode::Char('q' | 'C')) { Outcome::Close } else { Outcome::Ignored };
        };
        self.refresh(journal);
        let plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if let (Some(prefix), KeyCode::Char(c)) = (self.pending.take(), key.code) {
            let forward = prefix == ']';
            match c {
                'c' => self.jump_hunk(forward),
                'f' => {
                    let sel = self.selected();
                    self.select(if forward { sel + 1 } else { sel.saturating_sub(1) });
                    self.refresh(journal);
                }
                _ => {}
            }
            return Outcome::Consumed;
        }
        if plain {
            match key.code {
                KeyCode::Char('C') => return Outcome::Close,
                KeyCode::Char(c @ (']' | '[')) => {
                    self.pending = Some(c);
                    return Outcome::Consumed;
                }
                KeyCode::Char(c @ ('J' | 'K')) => {
                    let sel = self.selected();
                    self.select(if c == 'J' { sel + 1 } else { sel.saturating_sub(1) });
                    self.refresh(journal);
                    return Outcome::Consumed;
                }
                KeyCode::Char(c @ ('n' | 'N')) => {
                    self.jump_hunk(c == 'n');
                    return Outcome::Consumed;
                }
                KeyCode::Enter if self.sections.focus() == LIST => {
                    self.sections.set_focus(DIFF);
                    return Outcome::Consumed;
                }
                _ => {}
            }
        }
        let Some(nav) = nav_for(key) else { return Outcome::Ignored };
        let specs = Self::specs();
        let outcome = if self.sections.focus() == LIST {
            let list = self.list_lines(self.list_width, cx.theme);
            self.sections.handle(nav, &specs, &list)
        } else {
            self.sections.handle(nav, &specs, &self.diff)
        };
        self.refresh(journal);
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::activity::ActivityLog;
    use crate::window::panes::ActionLog;
    use lazyllm_core::journal::RunId;
    use ratatui::{Terminal, backend::TestBackend};

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn change(j: &Journal, run: RunId, tool: &str, path: &str, before: Option<&str>, after: Option<&str>) {
        let call = j.new_call();
        j.append(EventKind::ToolStarted { run, call, agent: None, tool: tool.into(), args: serde_json::json!({}) });
        let c = FileChange::compute(path, before.map(str::as_bytes), after.map(str::as_bytes)).unwrap();
        j.append(EventKind::FileChanged { run, call, change: c });
    }

    fn journal() -> Journal {
        let j = Journal::in_memory();
        j.open_session("s");
        let run = j.new_run();
        let base = (1..=20).fold(String::new(), |mut s, i| {
            let _ = writeln!(s, "line {i}");
            s
        });
        let edited = base.replace("line 3\n", "LINE 3\n").replace("line 18\n", "LINE 18\n");
        change(&j, run, "replace_in_file", "src/app.py", Some(&base), Some(&edited));
        change(&j, run, "write_file", "new.py", None, Some("print(1)\n"));
        change(&j, run, "replace_in_file", "src/app.py", Some(&edited), Some(&edited.replace("line 10\n", "")));
        j
    }

    fn screen(pane: &mut ChangesPane, cx: &PaneCx<'_>) -> String {
        let mut term = Terminal::new(TestBackend::new(120, 30)).unwrap();
        term.draw(|f| pane.render(f, f.area(), cx)).unwrap();
        let b = term.backend().buffer();
        (0..30).map(|y| (0..120).map(|x| b[(x, y)].symbol()).collect::<String>() + "\n").collect()
    }

    #[test]
    fn files_are_grouped_with_totals_and_their_changes() {
        let theme = Theme::default();
        let (activity, actions, empty) = (ActivityLog::new(), ActionLog::default(), LineBuffer::default());
        let j = journal();
        let cx = PaneCx { theme: &theme, activity: &activity, actions: &actions, explanation: &empty, journal: Some(&j) };
        let mut pane = ChangesPane::default();
        let out = screen(&mut pane, &cx);
        assert!(out.contains("Changes · 2 files · +3 −3"), "{out}");
        assert!(out.contains("app.py") && out.contains("new.py"), "{out}");
        assert!(out.contains("×2"), "app.py was changed twice: {out}");
        assert!(out.contains("change 1/2") && out.contains("change 2/2"), "{out}");
        assert!(out.contains("-line 3") && out.contains("+LINE 3"), "{out}");
        // Two hunks in the first change (lines 3 and 18), one in the second.
        assert_eq!(pane.hunks.len(), 3);
    }

    #[test]
    fn hunk_and_file_navigation() {
        let theme = Theme::default();
        let (activity, actions, empty) = (ActivityLog::new(), ActionLog::default(), LineBuffer::default());
        let j = journal();
        let cx = PaneCx { theme: &theme, activity: &activity, actions: &actions, explanation: &empty, journal: Some(&j) };
        let mut pane = ChangesPane::default();
        screen(&mut pane, &cx);

        pane.handle_key(key(KeyCode::Char('n')), &cx);
        assert_eq!(pane.sections.view(DIFF).cursor(&pane.diff), pane.hunks[0]);
        pane.handle_key(key(KeyCode::Char(']')), &cx);
        pane.handle_key(key(KeyCode::Char('c')), &cx);
        assert_eq!(pane.sections.view(DIFF).cursor(&pane.diff), pane.hunks[1]);
        pane.handle_key(key(KeyCode::Char('N')), &cx);
        assert_eq!(pane.sections.view(DIFF).cursor(&pane.diff), pane.hunks[0]);

        pane.handle_key(key(KeyCode::Char('J')), &cx);
        assert_eq!(pane.selected(), 1);
        let out = screen(&mut pane, &cx);
        assert!(out.contains("print(1)") && out.contains("created"), "{out}");
        pane.handle_key(key(KeyCode::Char('[')), &cx);
        pane.handle_key(key(KeyCode::Char('f')), &cx);
        assert_eq!(pane.selected(), 0);

        // Enter on the list moves to the diff; copying the diff gives +/- lines.
        pane.handle_key(key(KeyCode::Enter), &cx);
        assert_eq!(pane.sections.focus(), DIFF);
        match pane.handle_key(key(KeyCode::Char('y')), &cx) {
            Outcome::Yank { text, .. } => assert!(text.contains("-line 3\n+LINE 3"), "{text}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(pane.handle_key(key(KeyCode::Char('C')), &cx), Outcome::Close);
    }

    #[test]
    fn new_events_are_folded_in_incrementally() {
        let theme = Theme::default();
        let (activity, actions, empty) = (ActivityLog::new(), ActionLog::default(), LineBuffer::default());
        let j = journal();
        let mut pane = ChangesPane::default();
        {
            let cx = PaneCx { theme: &theme, activity: &activity, actions: &actions, explanation: &empty, journal: Some(&j) };
            screen(&mut pane, &cx);
        }
        let run = j.new_run();
        change(&j, run, "shell_command", "Makefile", None, Some("all:\n"));
        let cx = PaneCx { theme: &theme, activity: &activity, actions: &actions, explanation: &empty, journal: Some(&j) };
        let out = screen(&mut pane, &cx);
        assert!(out.contains("3 files") && out.contains("Makefile"), "{out}");
        // A new session resets the view.
        j.open_session("other");
        let out = screen(&mut pane, &cx);
        assert!(out.contains("No file changes"), "{out}");
    }

    #[test]
    fn long_directories_are_shortened_from_the_left() {
        assert_eq!(fit_left("crates/lazyllm-tui/src/window", 12), "…/src/window");
        assert_eq!(fit_left("src", 12), "src");
    }
}
