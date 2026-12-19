//! Activity (`T`): what the current request is doing, split into three
//! sections: summary (phase, timers, daemon health), timeline (every step)
//! and the live reasoning. `Tab`/`←→` move between them, `z` zooms one.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Frame, layout::{Constraint, Rect}};

use crate::window::keymap::{self, nav_for};
use crate::window::lines::LineSource;
use crate::window::scroll_view::ScrollView;
use crate::window::sections::{SectionSpec, Sections};
use crate::window::{Outcome, Pane, PaneCx, PaneKind, frame};

const SUMMARY: usize = 0;
const TIMELINE: usize = 1;
const REASONING: usize = 2;

pub struct ActivityPane {
    sections: Sections,
}

impl Default for ActivityPane {
    fn default() -> Self {
        Self {
            sections: Sections::new(vec![ScrollView::at_top(), ScrollView::following(), ScrollView::following()])
                .focused(TIMELINE),
        }
    }
}

impl ActivityPane {
    fn specs(cx: &PaneCx<'_>) -> [SectionSpec; 3] {
        [
            // 3 summary lines + the title row.
            SectionSpec::new("Summary", Constraint::Length(4)),
            SectionSpec::new("Timeline", Constraint::Min(3)),
            SectionSpec::new("Reasoning", Constraint::Percentage(40)).visible(!cx.activity.reasoning.is_empty()),
        ]
    }
}

impl Pane for ActivityPane {
    fn kind(&self) -> PaneKind {
        PaneKind::Activity
    }

    fn render(&mut self, f: &mut Frame, region: Rect, cx: &PaneCx<'_>) {
        let inner = frame(f, region, "Activity", keymap::HINT, cx.theme);
        if inner.height < 4 {
            return;
        }
        let specs = Self::specs(cx);
        let rects = self.sections.layout(inner, &specs);
        let titled = self.sections.titled(&specs);
        let summary = cx.activity.summary_lines(cx.theme);
        for (idx, rect) in rects.into_iter().enumerate() {
            let Some(rect) = rect else { continue };
            let src: &dyn LineSource = match idx {
                SUMMARY => &summary,
                TIMELINE => &cx.activity.timeline,
                _ => &cx.activity.reasoning,
            };
            self.sections.render_section(f, idx, rect, &specs[idx], titled, src, cx.theme);
        }
    }

    fn handle_key(&mut self, key: KeyEvent, cx: &PaneCx<'_>) -> Outcome {
        let plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if key.code == KeyCode::Char('T') && plain {
            return Outcome::Close;
        }
        let Some(nav) = nav_for(key) else { return Outcome::Ignored };
        let specs = Self::specs(cx);
        let summary;
        let src: &dyn LineSource = match self.sections.focus() {
            SUMMARY => {
                summary = cx.activity.summary_lines(cx.theme);
                &summary
            }
            TIMELINE => &cx.activity.timeline,
            REASONING => &cx.activity.reasoning,
            _ => unreachable!("three sections"),
        };
        self.sections.handle(nav, &specs, src)
    }

    fn is_live(&self, cx: &PaneCx<'_>) -> bool {
        cx.activity.phase().is_live()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::activity::ActivityLog;
    use crate::window::lines::LineBuffer;
    use crossterm::event::KeyEvent;
    use lazyllm_core::events::AgentActivity;
    use lazyllm_core::theme::Theme;
    use ratatui::{Terminal, backend::TestBackend};

    fn draw(pane: &mut ActivityPane, cx: &PaneCx<'_>) -> String {
        let mut term = Terminal::new(TestBackend::new(80, 30)).unwrap();
        term.draw(|f| pane.render(f, f.area(), cx)).unwrap();
        term.backend().buffer().content().iter().map(ratatui::buffer::Cell::symbol).collect()
    }

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    #[test]
    fn shows_three_sections_and_moves_focus() {
        let theme = Theme::default();
        let empty = LineBuffer::default();
        let no_actions = crate::window::panes::ActionLog::default();
        let mut log = ActivityLog::new();
        log.begin("qwen3:4b", None);
        log.on_reasoning("step one\nstep two");
        log.on_agent(AgentActivity::ToolCalls(vec![("grep".into(), "pattern=foo".into())]));
        let cx = PaneCx { theme: &theme, activity: &log, actions: &no_actions, explanation: &empty, journal: None };

        let mut pane = ActivityPane::default();
        let screen = draw(&mut pane, &cx);
        for needle in ["Activity", "Summary", "Timeline", "Reasoning", "grep", "step two"] {
            assert!(screen.contains(needle), "missing {needle}");
        }
        assert_eq!(pane.sections.focus(), TIMELINE);
        assert_eq!(pane.handle_key(key(KeyCode::Tab), &cx), Outcome::Consumed);
        assert_eq!(pane.sections.focus(), REASONING);
        assert_eq!(pane.handle_key(key(KeyCode::Right), &cx), Outcome::Consumed);
        assert_eq!(pane.sections.focus(), SUMMARY);
        assert_eq!(pane.handle_key(key(KeyCode::Left), &cx), Outcome::Consumed);
        assert_eq!(pane.sections.focus(), REASONING);

        // Copy the focused section (the reasoning).
        match pane.handle_key(key(KeyCode::Char('y')), &cx) {
            Outcome::Yank { text, .. } => assert_eq!(text, "step one\nstep two"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn zoom_then_esc_unzooms_then_closes() {
        let theme = Theme::default();
        let empty = LineBuffer::default();
        let no_actions = crate::window::panes::ActionLog::default();
        let mut log = ActivityLog::new();
        log.begin("m", None);
        log.on_reasoning("thinking");
        let cx = PaneCx { theme: &theme, activity: &log, actions: &no_actions, explanation: &empty, journal: None };

        let mut pane = ActivityPane::default();
        pane.handle_key(key(KeyCode::Char('z')), &cx);
        let screen = draw(&mut pane, &cx);
        assert!(screen.contains("Timeline · zoom"));
        assert!(!screen.contains("Reasoning"));
        assert_eq!(pane.handle_key(key(KeyCode::Esc), &cx), Outcome::Consumed);
        assert!(!pane.sections.is_zoomed());
        assert_eq!(pane.handle_key(key(KeyCode::Esc), &cx), Outcome::Close);
        assert_eq!(pane.handle_key(key(KeyCode::Char('T')), &cx), Outcome::Close);
    }

    #[test]
    fn hidden_reasoning_is_skipped_by_focus() {
        let theme = Theme::default();
        let empty = LineBuffer::default();
        let no_actions = crate::window::panes::ActionLog::default();
        let mut log = ActivityLog::new();
        log.begin("m", None);
        let cx = PaneCx { theme: &theme, activity: &log, actions: &no_actions, explanation: &empty, journal: None };
        let mut pane = ActivityPane::default();
        pane.handle_key(key(KeyCode::Tab), &cx);
        assert_eq!(pane.sections.focus(), SUMMARY);
    }
}
