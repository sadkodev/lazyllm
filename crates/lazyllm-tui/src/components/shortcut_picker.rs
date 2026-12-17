use lazyllm_core::config::ShortcutMode;
use lazyllm_core::shortcut::{ShortcutAction, key_event_to_string};
use lazyllm_core::theme::Theme;
use lazyllm_core::config::IconConfig;

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    text::{Line, Span},
    widgets::Paragraph,
};

use super::popup::{PopupFrame, PopupSize, SelectList, style};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerState {
    Browsing,
    Capturing { mode: ShortcutMode, action_idx: usize },
}

pub struct ShortcutPicker {
    pub current_mode: ShortcutMode,
    pub selected_idx: usize,
    pub state: PickerState,
    pub capture_result: Option<(ShortcutMode, ShortcutAction, String)>,
    pub error_message: Option<String>,
    actions: Vec<ShortcutAction>,
    mode_labels: Vec<(ShortcutMode, &'static str)>,
}

impl ShortcutPicker {
    pub fn new() -> Self {
        let mode_labels = vec![
            (ShortcutMode::Normal, "NORMAL"),
            (ShortcutMode::Insert, "INSERT"),
            // Visual mode uses the fixed vim grammar of the chat navigator
            // (see Help), so it has no rebindable actions here.
        ];
        Self {
            current_mode: ShortcutMode::Normal,
            selected_idx: 0,
            state: PickerState::Browsing,
            capture_result: None,
            error_message: None,
            actions: ShortcutAction::all_for_mode(ShortcutMode::Normal),
            mode_labels,
        }
    }

    pub fn switch_mode(&mut self, mode: ShortcutMode) {
        self.current_mode = mode;
        self.actions = ShortcutAction::all_for_mode(mode);
        self.selected_idx = 0;
        self.error_message = None;
    }

    pub fn next_mode(&mut self) {
        let idx = self.mode_labels.iter().position(|(m, _)| *m == self.current_mode);
        if let Some(i) = idx {
            let next = (i + 1) % self.mode_labels.len();
            self.switch_mode(self.mode_labels[next].0);
        }
    }

    pub fn prev_mode(&mut self) {
        let idx = self.mode_labels.iter().position(|(m, _)| *m == self.current_mode);
        if let Some(i) = idx {
            let prev = if i == 0 { self.mode_labels.len() - 1 } else { i - 1 };
            self.switch_mode(self.mode_labels[prev].0);
        }
    }

    pub fn next_item(&mut self) {
        if !self.actions.is_empty() {
            self.selected_idx = (self.selected_idx + 1) % self.actions.len();
        }
    }

    pub fn prev_item(&mut self) {
        if !self.actions.is_empty() {
            self.selected_idx = if self.selected_idx == 0 {
                self.actions.len() - 1
            } else {
                self.selected_idx - 1
            };
        }
    }

    pub fn start_capture(&mut self) {
        self.state = PickerState::Capturing {
            mode: self.current_mode,
            action_idx: self.selected_idx,
        };
        self.error_message = None;
    }

    pub fn handle_key_in_capture(&mut self, key: KeyEvent) -> CaptureResult {
        if key.code == KeyCode::Esc && key.modifiers == crossterm::event::KeyModifiers::NONE {
            self.state = PickerState::Browsing;
            return CaptureResult::Cancelled;
        }

        let binding_str = key_event_to_string(&key);
        if binding_str.is_empty() {
            self.state = PickerState::Browsing;
            return CaptureResult::Cancelled;
        }
        let action = self.actions[self.selected_idx];
        self.capture_result = Some((self.current_mode, action, binding_str));
        self.state = PickerState::Browsing;
        CaptureResult::Captured
    }

    pub fn get_selected_action(&self) -> Option<ShortcutAction> {
        self.actions.get(self.selected_idx).copied()
    }

    pub fn render(
        &mut self,
        f: &mut Frame,
        region: Rect,
        theme: &Theme,
        _icons: &IconConfig,
        bindings: &[(ShortcutAction, String)],
    ) {
        let hint_text: String = match &self.state {
            PickerState::Browsing => match &self.error_message {
                Some(err) => err.clone(),
                None => "j/k move · Tab mode · Enter rebind · Esc close".to_string(),
            },
            PickerState::Capturing { .. } => "Press the new key… · Esc cancel".to_string(),
        };

        let inner = PopupFrame::new("Shortcuts")
            .size(PopupSize::Medium)
            .content_rows(self.actions.len() as u16 + 2)
            .with_hint(&hint_text)
            .render(f, region, theme);

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(2), Constraint::Min(1)])
            .split(inner);

        // Mode tabs
        let mut tabs: Vec<Span> = Vec::with_capacity(self.mode_labels.len() * 2);
        for (i, (mode, label)) in self.mode_labels.iter().enumerate() {
            if i > 0 {
                tabs.push(Span::styled("  ", style::dim(theme)));
            }
            let st = if *mode == self.current_mode { style::selected(theme) } else { style::dim(theme) };
            tabs.push(Span::styled(format!(" {} ", label), st));
        }
        f.render_widget(Paragraph::new(Line::from(tabs)).style(style::base(theme)), chunks[0]);

        // Action list
        let capturing = matches!(self.state, PickerState::Capturing { .. });
        let rows: Vec<Line> = self
            .actions
            .iter()
            .enumerate()
            .map(|(i, action)| {
                let binding = if capturing && i == self.selected_idx {
                    "…".to_string()
                } else {
                    bindings
                        .iter()
                        .find(|(a, _)| *a == *action)
                        .map(|(_, b)| b.clone())
                        .unwrap_or_else(|| "—".to_string())
                };
                Line::from(vec![
                    Span::raw(format!("{:<18}", action.label())),
                    Span::styled(format!("{:>14}", binding), style::accent(theme)),
                    Span::styled(format!("   {}", action.description()), style::dim(theme)),
                ])
            })
            .collect();
        SelectList::new(rows)
            .selected(Some(self.selected_idx))
            .render(f, chunks[1], theme);
    }
}

pub enum CaptureResult {
    Captured,
    Cancelled,
}
