use lazyllm_core::config::ShortcutMode;
use lazyllm_core::shortcut::{ShortcutAction, key_event_to_string};
use lazyllm_core::theme::Theme;
use lazyllm_core::config::IconConfig;
use super::{ BORDER_COLOR, BG_EMULATOR, FG_DIM};

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph},
};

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
            (ShortcutMode::Visual, "VISUAL"),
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
        area: Rect,
        theme: &Theme,
        icons: &IconConfig,
        bindings: &[(ShortcutAction, String)],
        input_rows: u16,
    ) {
        let hint_text = match &self.state {
            PickerState::Browsing => {
                if let Some(err) = &self.error_message {
                    format!(" {} ", err)
                } else {
                    " ↑↓: Navigate | Tab: Mode | Enter: Rebind | Esc: Close ".to_string()
                }
            }
            PickerState::Capturing { .. } => {
                " Press new key... | Esc: Cancel ".to_string()
            }
        };

        let inner = super::popup::PopupFrame::new("Shortcuts")
            .with_hint(&hint_text)
            .render(f, area, input_rows, theme);

        let accent = Theme::to_ratatui_color(theme.colors.accent_primary);
        let selection_bg = theme.bg_cursor();

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(1),
            ])
            .split(inner);

        let mode_area = chunks[0];
        let list_area = chunks[1];

        // Mode tabs
        let mode_tabs: Vec<Span> = self.mode_labels.iter().enumerate().flat_map(|(i, (mode, label))| {
            let is_active = *mode == self.current_mode;
            let style = if is_active {
                Style::default().fg(accent).bg(selection_bg).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.fg_dim()).bg(Color::Black)
            };
            let tab = Span::styled(format!(" {} ", label), style);
            let sep = if i < self.mode_labels.len() - 1 {
                Span::styled(" │ ", Style::default().fg(theme.fg_dim()).bg(Color::Black))
            } else {
                Span::styled(" ", Style::default().bg(theme.popup_bg()))
            };
            vec![tab, sep]
        }).collect();

        f.render_widget(
            Paragraph::new(Line::from(mode_tabs))
                .style(Style::default().bg(theme.popup_bg())),
            mode_area,
        );

        // Action list
        let items: Vec<ListItem> = self.actions.iter().enumerate().map(|(i, action)| {
            let is_selected = i == self.selected_idx;
            let binding = bindings.iter()
                .find(|(a, _)| *a == *action)
                .map(|(_, b)| b.clone())
                .unwrap_or_else(|| "—".to_string());

            let action_style = if is_selected {
                Style::default().fg(theme.foreground()).bg(selection_bg).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.fg_muted()).bg(Color::Black)
            };

            let binding_style = if is_selected {
                Style::default().fg(accent).bg(selection_bg).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.fg_bold()).bg(Color::Black)
            };

            let desc_style = if is_selected {
                Style::default().fg(theme.fg_dim()).bg(selection_bg)
            } else {
                Style::default().fg(theme.fg_dim()).bg(Color::Black)
            };

            let spans = vec![
                Span::styled(if is_selected { format!(" {} ", icons.cursor) } else { "   ".to_string() }, action_style),
                Span::styled(format!("{:<17}", action.label()), action_style),
                Span::styled(format!(" {:>16}", binding), binding_style),
                Span::styled("  │ ".to_string(), desc_style),
                Span::styled(action.description().to_string(), desc_style),
            ];
            ListItem::new(Line::from(spans))
        }).collect();

        let list = List::new(items)
            .style(Style::default().bg(theme.popup_bg()));
        f.render_widget(list, list_area);
    }
}

pub enum CaptureResult {
    Captured,
    Cancelled,
}
