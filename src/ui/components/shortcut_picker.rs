use crate::domain::config::ShortcutMode;
use crate::domain::shortcut::{ShortcutAction, key_event_to_string};
use crate::domain::theme::Theme;
use crate::domain::config::IconConfig;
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
    ) {
        let popup_area = centered_rect(60, 70, area);
        f.render_widget(Clear, popup_area);

        let emulator_bg = Color::Rgb(2, 4, 8);
        let selection_bg = Color::Rgb(12, 17, 23);
        let border_color = Color::Rgb(40, 40, 40);
        let accent = Theme::to_ratatui_color(theme.colors.accent_primary);
        let dim_color = Color::Rgb(100, 110, 120);

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(5),
                Constraint::Length(3),
            ])
            .split(popup_area);

        let mode_area = chunks[0];
        let list_area = chunks[1];
        let hint_area = chunks[2];

        let mode_tabs: Vec<Span> = self.mode_labels.iter().enumerate().flat_map(|(i, (mode, label))| {
            let is_active = *mode == self.current_mode;
            let style = if is_active {
                Style::default().fg(accent).bg(selection_bg).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(dim_color).bg(emulator_bg)
            };
            let tab = Span::styled(format!(" {} ", label), style);
            let sep = if i < self.mode_labels.len() - 1 {
                Span::styled(" │ ", Style::default().fg(Color::Rgb(40, 40, 40)).bg(emulator_bg))
            } else {
                Span::styled(" ", Style::default().bg(emulator_bg))
            };
            vec![tab, sep]
        }).collect();

        let mode_block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .style(Style::default().bg(emulator_bg))
            .title(format!(" {} Shortcuts ", icons.model));
        f.render_widget(
            Paragraph::new(Line::from(mode_tabs)).block(mode_block),
            mode_area,
        );

        let items: Vec<ListItem> = self.actions.iter().enumerate().map(|(i, action)| {
            let is_selected = i == self.selected_idx;
            let binding = bindings.iter()
                .find(|(a, _)| *a == *action)
                .map(|(_, b)| b.clone())
                .unwrap_or_else(|| "—".to_string());

            let action_style = if is_selected {
                Style::default().fg(Color::White).bg(selection_bg).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Gray).bg(emulator_bg)
            };

            let binding_style = if is_selected {
                Style::default().fg(accent).bg(selection_bg).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Yellow).bg(emulator_bg)
            };

            let desc_style = if is_selected {
                Style::default().fg(dim_color).bg(selection_bg)
            } else {
                Style::default().fg(Color::Rgb(60, 60, 60)).bg(emulator_bg)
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
            .block(Block::default()
                .borders(Borders::LEFT | Borders::RIGHT)
                .border_style(Style::default().fg(border_color))
                .style(Style::default().bg(emulator_bg)));
        f.render_widget(list, list_area);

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
        let hint_style = match &self.state {
            PickerState::Capturing { .. } => Style::default().fg(Color::Yellow).bg(Color::Rgb(30, 30, 10)),
            _ if self.error_message.is_some() => Style::default().fg(Color::Red).bg(emulator_bg),
            _ => Style::default().fg(dim_color).bg(emulator_bg),
        };

        let hint_block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .style(Style::default().bg(emulator_bg));
        f.render_widget(Paragraph::new(Line::from(Span::styled(hint_text, hint_style))).block(hint_block), hint_area);
    }
}

pub enum CaptureResult {
    Captured,
    Cancelled,
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}
