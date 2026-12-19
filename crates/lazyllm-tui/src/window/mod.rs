//! Window system: every overlay that shows content (activity, agent
//! actions, help, explanations, tool output, and future history / diff /
//! file views) is a [`Pane`] managed by [`Windows`].
//!
//! # Pieces
//!
//! - [`lines::LineBuffer`]: content, already split into lines, bounded,
//!   addressed by absolute index. Producers append to it whether or not a
//!   window is open.
//! - [`scroll_view::ScrollView`]: view state over a [`lines::LineSource`]
//!   (cursor, follow-the-tail, selection). Virtualised rendering: a frame
//!   costs O(visible rows).
//! - [`sections::Sections`]: a window split into sections, with focus
//!   (`Tab`/`←→`), zoom (`z`) and per-section title rows.
//! - [`keymap`]: the single keymap all windows share.
//! - [`Pane`]: one window. It owns only view state; shared data comes in
//!   through [`PaneCx`] at render and key time, so producers never need to
//!   know which windows are open.
//!
//! # Adding a window
//!
//! 1. Put its data where producers can append to it (a `LineBuffer` field
//!    of `Tui`) and expose it in [`PaneCx`] — or read the session journal
//!    (`PaneCx::journal`), which already has every run, tool call and file
//!    change with exact hunks.
//! 2. Implement [`Pane`]: describe its sections with [`sections::SectionSpec`],
//!    hand each one its [`lines::LineSource`], delegate keys to
//!    [`sections::Sections::handle`].
//! 3. Open it with `Tui::open_window`.

// Small accessors and builders: `#[must_use]` on each would be noise.
#![allow(clippy::must_use_candidate, clippy::return_self_not_must_use)]

pub mod icons;
pub mod keymap;
pub mod lines;
pub mod panes;
pub mod scroll_view;
pub mod sections;
pub mod wrap;

use crossterm::event::KeyEvent;
use lazyllm_core::theme::Theme;
use ratatui::{Frame, layout::Rect};

use crate::components::activity::ActivityLog;
use crate::components::popup::{PopupFrame, PopupSize};
use lines::LineBuffer;

/// What a window asks the app to do after a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Not a key for this window; the app may handle it.
    Ignored,
    /// Handled; redraw.
    Consumed,
    /// Close this window.
    Close,
    /// Put this text on the clipboard.
    Yank { text: String, lines: usize },
    /// Close the window and send this text to the agent.
    Send(String),
}

/// Identity of a window, used to toggle it and to avoid opening it twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneKind {
    Activity,
    Actions,
    Changes,
    Help,
    Explanation,
    Shell,
    Text,
}

/// Shared data windows read from. Borrowed from `Tui` for one render or
/// one key, so a window never holds a copy of it.
pub struct PaneCx<'a> {
    pub theme: &'a Theme,
    pub activity: &'a ActivityLog,
    pub actions: &'a panes::ActionLog,
    pub explanation: &'a LineBuffer,
    /// Session journal (runs, tool calls, file changes). Keep a
    /// `journal::Cursor` in the pane and read new events with
    /// `Journal::since` when rendering: never copy the history.
    pub journal: Option<&'a lazyllm_core::journal::Journal>,
}

pub trait Pane: Send {
    fn kind(&self) -> PaneKind;
    fn render(&mut self, f: &mut Frame, region: Rect, cx: &PaneCx<'_>);
    fn handle_key(&mut self, key: KeyEvent, cx: &PaneCx<'_>) -> Outcome;
    /// The window shows something that changes with time alone (timers),
    /// so it needs redraws on ticks.
    fn is_live(&self, _cx: &PaneCx<'_>) -> bool {
        false
    }
    /// The window covers whatever is under it, so windows below need not be
    /// drawn.
    fn is_opaque(&self) -> bool {
        true
    }
}

/// Stack of open windows; the top one has the keyboard.
#[derive(Default)]
pub struct Windows {
    stack: Vec<Box<dyn Pane>>,
}

impl Windows {
    pub fn is_open(&self) -> bool {
        !self.stack.is_empty()
    }

    pub fn top_kind(&self) -> Option<PaneKind> {
        self.stack.last().map(|p| p.kind())
    }

    pub fn contains(&self, kind: PaneKind) -> bool {
        self.stack.iter().any(|p| p.kind() == kind)
    }

    /// Open `pane` on top. A window of the same kind (other than generic
    /// text) is replaced instead of stacked twice.
    pub fn open(&mut self, pane: Box<dyn Pane>) {
        let kind = pane.kind();
        if kind != PaneKind::Text {
            self.stack.retain(|p| p.kind() != kind);
        }
        self.stack.push(pane);
    }

    pub fn close_top(&mut self) {
        self.stack.pop();
    }

    pub fn close(&mut self, kind: PaneKind) {
        self.stack.retain(|p| p.kind() != kind);
    }

    /// Draw the visible windows, bottom to top: from the topmost opaque
    /// one up (what is under it would be painted over anyway).
    pub fn render(&mut self, f: &mut Frame, region: Rect, cx: &PaneCx<'_>) {
        let from = self.stack.iter().rposition(|p| p.is_opaque()).unwrap_or(0);
        for pane in &mut self.stack[from..] {
            pane.render(f, region, cx);
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent, cx: &PaneCx<'_>) -> Outcome {
        self.stack.last_mut().map_or(Outcome::Ignored, |p| p.handle_key(key, cx))
    }

    pub fn is_live(&self, cx: &PaneCx<'_>) -> bool {
        self.stack.last().is_some_and(|p| p.is_live(cx))
    }
}

/// Standard frame of a content window; returns the inner area.
pub fn frame(f: &mut Frame, region: Rect, title: &str, hint: &str, theme: &Theme) -> Rect {
    PopupFrame::new(title).size(PopupSize::Large).with_hint(hint).render(f, region, theme)
}
