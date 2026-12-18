//! Single-section text windows: help, tool/shell output, debug info, and
//! the streamed answer of an Explain/Review action.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{Frame, layout::{Constraint, Rect}};

use crate::components::popup::render_empty;
use crate::window::keymap::{self, nav_for};
use crate::window::lines::{LineBuffer, LineSource, LineStyle};
use crate::window::scroll_view::ScrollView;
use crate::window::sections::{SectionSpec, Sections};
use crate::window::{Outcome, Pane, PaneCx, PaneKind, frame};

enum Doc {
    Owned(LineBuffer),
    /// Live: `PaneCx::explanation`.
    Explanation,
}

/// What Enter does.
enum Enter {
    Nothing,
    Close,
    /// Send the raw content to the agent, behind this prefix.
    Send(&'static str),
}

pub struct TextPane {
    kind: PaneKind,
    title: String,
    doc: Doc,
    raw: String,
    enter: Enter,
    sections: Sections,
    hint: &'static str,
}

impl TextPane {
    fn new(kind: PaneKind, title: impl Into<String>, doc: Doc, view: ScrollView) -> Self {
        Self {
            kind,
            title: title.into(),
            doc,
            raw: String::new(),
            enter: Enter::Close,
            sections: Sections::new(vec![view]),
            hint: keymap::HINT_SINGLE,
        }
    }

    pub fn help(title: impl Into<String>, text: &str) -> Self {
        let mut pane = Self::new(PaneKind::Help, title, Doc::Owned(LineBuffer::from_text(text, LineStyle::Normal)), ScrollView::at_top());
        pane.enter = Enter::Nothing;
        pane
    }

    /// Any static text (debug info, error details).
    pub fn text(title: impl Into<String>, text: &str) -> Self {
        Self::new(PaneKind::Text, title, Doc::Owned(LineBuffer::from_text(text, LineStyle::Normal)), ScrollView::at_top())
    }

    /// Shell output; Enter sends it to the agent.
    pub fn shell(output: String) -> Self {
        let mut pane = Self::new(
            PaneKind::Shell,
            "Shell Output",
            Doc::Owned(LineBuffer::from_text(&output, LineStyle::Normal)),
            ScrollView::at_top(),
        );
        pane.raw = output;
        pane.enter = Enter::Send("[USER_APPROVED_STDOUT] ");
        pane.hint = "j/k move · y copy · Enter send to agent · q close";
        pane
    }

    /// Streamed answer of an Explain/Review action.
    pub fn explanation() -> Self {
        Self::new(PaneKind::Explanation, "AI Explanation", Doc::Explanation, ScrollView::following())
    }

    fn specs() -> [SectionSpec; 1] {
        [SectionSpec::new("Text", Constraint::Min(1))]
    }
}

impl Pane for TextPane {
    fn kind(&self) -> PaneKind {
        self.kind
    }

    fn render(&mut self, f: &mut Frame, region: Rect, cx: &PaneCx<'_>) {
        let inner = frame(f, region, self.title.trim(), self.hint, cx.theme);
        let specs = Self::specs();
        let rects = self.sections.layout(inner, &specs);
        let Some(rect) = rects[0] else { return };
        // The source borrows `self.doc` while the view in `self.sections`
        // is mutated: disjoint fields.
        let src: &dyn LineSource = match &self.doc {
            Doc::Owned(buf) => buf,
            Doc::Explanation => cx.explanation,
        };
        if src.is_empty() {
            let msg = if self.kind == PaneKind::Explanation { "waiting for the answer…" } else { "(empty)" };
            render_empty(f, rect, msg, cx.theme);
            return;
        }
        self.sections.render_section(f, 0, rect, &specs[0], false, src, cx.theme);
    }

    fn handle_key(&mut self, key: KeyEvent, cx: &PaneCx<'_>) -> Outcome {
        if key.code == KeyCode::Enter {
            return match self.enter {
                Enter::Nothing => Outcome::Consumed,
                Enter::Close => Outcome::Close,
                Enter::Send(prefix) => Outcome::Send(format!("{prefix}{}", self.raw)),
            };
        }
        let Some(nav) = nav_for(key) else { return Outcome::Ignored };
        let specs = Self::specs();
        let src: &dyn LineSource = match &self.doc {
            Doc::Owned(buf) => buf,
            Doc::Explanation => cx.explanation,
        };
        self.sections.handle(nav, &specs, src)
    }
}
