//! Windows split into stacked sections (e.g. Activity: summary, timeline,
//! reasoning). Handles focus, zoom and the section title rows, and turns
//! keys into an [`Outcome`] so every split window behaves the same.

use lazyllm_core::theme::Theme;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    text::{Line, Span},
    widgets::Paragraph,
};

use super::Outcome;
use super::keymap::Nav;
use super::lines::{LineSource, LineStyle};
use super::scroll_view::{ScrollView, ViewEffect};
use crate::components::popup::style;

/// How one section is laid out this frame.
#[derive(Debug, Clone)]
pub struct SectionSpec {
    pub title: &'static str,
    pub constraint: Constraint,
    /// Hidden sections take no space and cannot be focused.
    pub visible: bool,
}

impl SectionSpec {
    pub fn new(title: &'static str, constraint: Constraint) -> Self {
        Self { title, constraint, visible: true }
    }

    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }
}

#[derive(Debug, Clone)]
pub struct Sections {
    views: Vec<ScrollView>,
    focus: usize,
    zoomed: bool,
}

impl Sections {
    /// # Panics
    /// If `views` is empty.
    pub fn new(views: Vec<ScrollView>) -> Self {
        assert!(!views.is_empty(), "a window has at least one section");
        Self { views, focus: 0, zoomed: false }
    }

    /// Start with section `idx` focused.
    pub fn focused(mut self, idx: usize) -> Self {
        self.focus = idx.min(self.views.len() - 1);
        self
    }

    pub fn focus(&self) -> usize {
        self.focus
    }

    pub fn is_zoomed(&self) -> bool {
        self.zoomed
    }

    pub fn view(&self, idx: usize) -> &ScrollView {
        &self.views[idx]
    }

    fn visible(specs: &[SectionSpec]) -> Vec<usize> {
        specs.iter().enumerate().filter(|(_, s)| s.visible).map(|(i, _)| i).collect()
    }

    /// Keep focus on a visible section.
    fn settle(&mut self, specs: &[SectionSpec]) {
        let vis = Self::visible(specs);
        if let Some(&first) = vis.first().filter(|_| !vis.contains(&self.focus)) {
            self.focus = first;
        }
        if vis.len() < 2 {
            self.zoomed = false;
        }
    }

    /// Translate a key into what the window should do.
    pub fn handle(&mut self, nav: Nav, specs: &[SectionSpec], focused_src: &dyn LineSource) -> Outcome {
        self.settle(specs);
        let vis = Self::visible(specs);
        match nav {
            Nav::NextSection | Nav::PrevSection => {
                if vis.len() > 1 {
                    let at = vis.iter().position(|&i| i == self.focus).unwrap_or(0);
                    let next = if nav == Nav::NextSection { (at + 1) % vis.len() } else { (at + vis.len() - 1) % vis.len() };
                    self.focus = vis[next];
                }
                Outcome::Consumed
            }
            Nav::Zoom => {
                if vis.len() > 1 {
                    self.zoomed = !self.zoomed;
                }
                Outcome::Consumed
            }
            Nav::Close => Outcome::Close,
            _ => match self.views[self.focus].apply(nav, focused_src) {
                ViewEffect::Moved => Outcome::Consumed,
                ViewEffect::Yank { text, lines } => Outcome::Yank { text, lines },
                ViewEffect::Unhandled if nav == Nav::Back => {
                    if self.zoomed {
                        self.zoomed = false;
                        Outcome::Consumed
                    } else {
                        Outcome::Close
                    }
                }
                ViewEffect::Unhandled => Outcome::Ignored,
            },
        }
    }

    /// Rects for each section (`None` = hidden), title rows included.
    pub fn layout(&mut self, area: Rect, specs: &[SectionSpec]) -> Vec<Option<Rect>> {
        self.settle(specs);
        let mut out = vec![None; specs.len()];
        if self.zoomed {
            out[self.focus] = Some(area);
            return out;
        }
        let vis = Self::visible(specs);
        let constraints: Vec<Constraint> = vis.iter().map(|&i| specs[i].constraint).collect();
        let rects = Layout::default().direction(Direction::Vertical).constraints(constraints).split(area);
        for (k, &i) in vis.iter().enumerate() {
            out[i] = Some(rects[k]);
        }
        out
    }

    /// Whether title rows are drawn (only when there is more than one
    /// section to tell apart, or the window is zoomed into one).
    pub fn titled(&self, specs: &[SectionSpec]) -> bool {
        self.zoomed || Self::visible(specs).len() > 1
    }

    /// Draw section `idx` (its title row, then its content) in `rect`.
    #[allow(clippy::too_many_arguments)]
    pub fn render_section(
        &mut self,
        f: &mut Frame,
        idx: usize,
        rect: Rect,
        spec: &SectionSpec,
        titled: bool,
        src: &dyn LineSource,
        theme: &Theme,
    ) {
        let focused = idx == self.focus;
        let body = if titled && rect.height > 1 {
            let (line, total) = self.views[idx].position(src);
            let label = if self.zoomed { format!("{} · zoom", spec.title) } else { spec.title.to_string() };
            let right = if total > 0 { format!(" {line}/{total} ") } else { String::new() };
            title_row(f, Rect { height: 1, ..rect }, &label, &right, focused, theme);
            Rect { y: rect.y + 1, height: rect.height - 1, ..rect }
        } else {
            rect
        };
        self.views[idx].render(f, body, src, focused, theme);
    }
}

/// `─ Title ─────────────── 12/40 ─`, accented when focused.
fn title_row(f: &mut Frame, area: Rect, title: &str, right: &str, focused: bool, theme: &Theme) {
    use unicode_width::UnicodeWidthStr;
    let rule = if focused { style::accent(theme) } else { style::border(theme) };
    let name = if focused { style::accent(theme) } else { LineStyle::Muted.style(theme) };
    let left = format!(" {title} ");
    let fill = (area.width as usize).saturating_sub(1 + left.width() + right.width() + 1);
    let line = Line::from(vec![
        Span::styled("─", rule),
        Span::styled(left, name),
        Span::styled("─".repeat(fill), rule),
        Span::styled(right.to_string(), style::dim(theme)),
        Span::styled("─", rule),
    ]);
    f.render_widget(Paragraph::new(line), area);
}
