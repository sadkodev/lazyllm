use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph},
};
use std::path::PathBuf;
use unicode_width::UnicodeWidthStr;

use super::{TuiMode, AgentMode};
use lazyllm_app::use_cases::shortcut_management::ShortcutEngine;
use lazyllm_core::config::{CommandsConfig, ShortcutConfig, ShortcutMode};
use lazyllm_core::context::{ContextTrigger, Suggestion};
use lazyllm_core::shortcut::ShortcutAction;
use lazyllm_core::theme::Theme;
use lazyllm_app::context::analyzer::ContextAnalyzer;
use crate::event::AppEvent;
use crate::clipboard::{clipboard_copy, clipboard_paste};
use crate::components::input_buffer::InputBuffer;
use super::input::{InputArea, PasteMarker};

impl InputArea {
    pub fn on_key(&mut self, key: KeyEvent) -> Option<AppEvent> {
        if key.modifiers.contains(KeyModifiers::ALT) && key.code == KeyCode::Char('n') {
            return Some(AppEvent::OpenShellPopup(None));
        }

        if key.modifiers.contains(KeyModifiers::CONTROL) && key.modifiers.contains(KeyModifiers::ALT) {
            let content = if self.mode == TuiMode::Visual {
                self.buffer.get_selected_text()
            } else {
                let text = self.buffer.as_str();
                if text.is_empty() { None } else { Some(text) }
            };
            return Some(AppEvent::OpenShellPopup(content));
        }

        let smode = self.current_shortcut_mode();
        if let Some(action) = self.shortcut_engine.resolve(&key, smode) {
            return self.handle_action(action, &key);
        }

        if !self.suggestions.is_empty() {
            match key.code {
                KeyCode::Tab => {
                    self.apply_suggestion();
                    return None;
                }
                KeyCode::Enter => {
                    self.apply_suggestion();
                    // After applying a suggestion with Enter, we want to actually SEND it
                    // so we re-resolve the action or just manually trigger it.
                    let smode = self.current_shortcut_mode();
                    if let Some(action) = self.shortcut_engine.resolve(&key, smode) {
                        return self.handle_action(action, &key);
                    }
                    return None;
                }
                KeyCode::Down => {
                    self.selected_suggestion =
                        (self.selected_suggestion + 1) % self.suggestions.len();
                    self.apply_suggestion_internal(false);
                    return None;
                }
                KeyCode::Up => {
                    if self.selected_suggestion == 0 {
                        self.selected_suggestion = self.suggestions.len() - 1;
                    } else {
                        self.selected_suggestion -= 1;
                    }
                    self.apply_suggestion_internal(false);
                    return None;
                }
                KeyCode::Esc => {
                    self.suggestions.clear();
                    return None;
                }
                _ => {}
            }
        }

        match self.mode {
            TuiMode::Insert | TuiMode::Command => self.handle_insert_key(key),
            TuiMode::Normal | TuiMode::Watch => self.handle_normal_key(key),
            TuiMode::Visual => self.handle_visual_key(key),
        }
    }

    pub(crate) fn handle_action(&mut self, action: ShortcutAction, _key: &KeyEvent) -> Option<AppEvent> {
        match action {
            ShortcutAction::Quit => Some(AppEvent::Quit),
            ShortcutAction::EnterInsert => {
                self.set_mode(TuiMode::Insert);
                None
            }
            ShortcutAction::EnterNormal => {
                self.set_mode(TuiMode::Normal);
                None
            }
            ShortcutAction::EnterVisual => {
                // Visual mode navigates the chat, not the prompt.
                self.set_mode(TuiMode::Visual);
                None
            }
            ShortcutAction::EnterVisualLinewise => {
                self.set_mode(TuiMode::Visual);
                self.visual_linewise_pending = true;
                None
            }
            ShortcutAction::EnterCommand => {
                self.set_mode(TuiMode::Command);
                None
            }
            ShortcutAction::SendMessage => {
                let text = self.buffer.as_str().trim().to_string();
                if text.is_empty() {
                    self.suggestions.clear();
                    return None;
                }

                let (cmd_full, is_cmd, cmd_trigger) = if self.mode == TuiMode::Command {
                    (text.clone(), true, '/')
                } else if text.starts_with('/') {
                    (text[1..].trim().to_string(), true, '/')
                } else if text.starts_with('$') {
                    (text[1..].trim().to_string(), true, '$')
                } else {
                    ("".to_string(), false, ' ')
                };

                if is_cmd {
                    let cmd_name = cmd_full.split_whitespace().next().unwrap_or("").to_string();
                    let cmd_args: Vec<&str> = cmd_full.split_whitespace().collect();
                    let rest_args = if cmd_args.len() > 1 { cmd_args[1..].join(" ") } else { String::new() };

                    if let Some(cmd) = self.commands_config.find_command(&cmd_name, cmd_trigger) {
                        self.buffer.clear();
                        self.suggestions.clear();


                        match cmd.name.as_str() {
                            "clear" => {
                                return Some(AppEvent::SendMessage("/clear".to_string()));
                            }
                            "model" => {
                                if !rest_args.is_empty() {
                                    if let Some(actual_name) = self.available_models.iter().find(|m| m.to_lowercase() == rest_args.to_lowercase()) {
                                        return Some(AppEvent::SendMessage(format!("/model {}", actual_name)));
                                    }
                                }
                                return Some(AppEvent::OpenModelPicker);
                            }
                            "session" => {
                                return Some(AppEvent::OpenSessions);
                            }
                            "exit" | "quit" | "q" => {
                                return Some(AppEvent::Quit);
                            }
                            "help" => {
                                return Some(AppEvent::ShowHelp);
                            }
                            "watch" => {
                                return Some(AppEvent::StartWatchMode);
                            }
                            "mcp" => {
                                return Some(AppEvent::OpenMcpList(vec![]));
                            }
                            "explain" | "review" => {
                                if cmd.requires_context {
                                    let command = if cmd.name == "explain" { "/explain" } else { "/review" };
                                    return Some(AppEvent::ParallelActionRequest {
                                        command: command.to_string(),
                                        context: rest_args,
                                    });
                                }
                            }
                            "lsp" => {
                                return Some(AppEvent::LspContext { command: "$lsp".into(), args: rest_args });
                            }
                            "git" => {
                                return Some(AppEvent::GitContext { command: "$git".into(), args: rest_args });
                            }
                            "dbg" => {
                                return Some(AppEvent::DebugContext { command: "$dbg".into(), args: rest_args });
                            }
                            "agent" | "plan" => {
                                // Route through to TUI handler (SendMessage)
                                let full_text = format!("{}{}{}",
                                    cmd_trigger, cmd_name,
                                    if rest_args.is_empty() { String::new() } else { format!(" {}", rest_args) }
                                );
                                return Some(AppEvent::SendMessage(full_text));
                            }
                            _ => {}
                        }
                    }

                    if self.mode == TuiMode::Command || text.starts_with('/') || text.starts_with('$') {
                        self.buffer.clear();
                        self.suggestions.clear();

                        return Some(AppEvent::SendMessage(format!("[TOOL_ERROR] Unknown command: {}{}", cmd_trigger, cmd_full)));
                    }
                } else {
                    self.suggestions.clear();
                }

                let full_text = self.get_full_text();
                Some(AppEvent::SendMessage(full_text))
            }
            ShortcutAction::NewLine => {
                self.buffer.insert('\n');
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            ShortcutAction::ClearChat => {
                self.buffer.clear();
                Some(AppEvent::ClearChat)
            }
            ShortcutAction::ShowHelp => Some(AppEvent::ShowHelp),
            ShortcutAction::OpenModelPicker => {
                let text = self.buffer.as_str();
                if text.trim().starts_with("/model") {
                    self.buffer.clear();
                }
                Some(AppEvent::OpenModelPicker)
            }
            ShortcutAction::OpenSessions => Some(AppEvent::OpenSessions),
            ShortcutAction::OpenSearch => Some(AppEvent::OpenSearch),
            ShortcutAction::OpenActionMenu => Some(AppEvent::OpenActionMenu),
            ShortcutAction::OpenShortcutEditor => Some(AppEvent::OpenShortcutEditor),
            ShortcutAction::CursorUp
            | ShortcutAction::CursorDown
            | ShortcutAction::CursorLeft
            | ShortcutAction::CursorRight
            | ShortcutAction::WordForward
            | ShortcutAction::WordBackward
            | ShortcutAction::LineStart
            | ShortcutAction::LineEnd
            | ShortcutAction::ToggleLinewise
            | ShortcutAction::StartSelection
            | ShortcutAction::CopySelection
            | ShortcutAction::JumpNextMatch
            | ShortcutAction::JumpPrevMatch => None,
            ShortcutAction::NextAgentMode => {
                let next = match self.agent_mode {
                    AgentMode::None => AgentMode::Plan,
                    AgentMode::Plan => AgentMode::Build,
                    AgentMode::Build => AgentMode::Explore,
                    AgentMode::Explore => AgentMode::None,
                };
                self.agent_mode = next;
                Some(AppEvent::AgentModeChanged(next))
            }
        }
    }

    pub(crate) fn handle_insert_key(&mut self, key: KeyEvent) -> Option<AppEvent> {
        let smode = ShortcutMode::from(&self.mode);
        if let Some(action) = self.shortcut_engine.resolve(&key, smode) {
            return self.handle_action(action, &key);
        }

        // Shift marker positions when editing after a paste
        self.update_marker_positions_after_edit();

        match key.code {
            KeyCode::Char(c) => {
                // If cursor is inside a marker area, NOP (badge is immovable)
                let cursor = self.buffer.cursor();
                if self.is_inside_marker(cursor) {
                    return None;
                }
                self.buffer.insert(c);
                self.shift_marker_positions(cursor, 1);
                self.desired_col = None;
                self.update_suggestions();
                self.scroll_to_cursor();
                None
            }
            KeyCode::Backspace => {
                let cursor = self.buffer.cursor();
                // If cursor is inside a marker, delete entire badge + marker
                if let Some(marker_idx) = self.paste_markers.iter().position(|m| cursor > m.start && cursor <= m.end) {
                    let m = &self.paste_markers[marker_idx];
                    let badge_len = m.end - m.start;
                    self.buffer.replace_range(m.start, m.end, "");
                    self.shift_marker_positions(m.start, -(badge_len as isize));
                    self.paste_markers.remove(marker_idx);
                    self.desired_col = None;
                    self.update_suggestions();
                    self.scroll_to_cursor();
                    return None;
                }
                // If cursor is right after a marker, delete the entire marker
                if let Some(marker_idx) = self.paste_markers.iter().position(|m| cursor == m.end) {
                    let m = &self.paste_markers[marker_idx];
                    let badge_len = m.end - m.start;
                    self.buffer.replace_range(m.start, m.end, "");
                    self.shift_marker_positions(m.start, -(badge_len as isize));
                    self.paste_markers.remove(marker_idx);
                    self.desired_col = None;
                    self.update_suggestions();
                    self.scroll_to_cursor();
                    return None;
                }
                self.buffer.delete();
                self.shift_marker_positions(cursor, -1);
                self.desired_col = None;
                self.update_suggestions();
                self.scroll_to_cursor();
                None
            }
            KeyCode::Left => {
                let cursor = self.buffer.cursor();
                // If at marker end, jump to marker start
                if let Some(jump_to) = self.is_at_marker_boundary(cursor, "left") {
                    self.buffer.set_cursor(jump_to);
                } else {
                    self.buffer.move_left();
                }
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Right => {
                let cursor = self.buffer.cursor();
                // If at marker start, jump to marker end
                if let Some(jump_to) = self.is_at_marker_boundary(cursor, "right") {
                    self.buffer.set_cursor(jump_to);
                } else {
                    self.buffer.move_right();
                }
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Up => {
                self.move_cursor_vertical(-1);
                None
            }
            KeyCode::Down => {
                self.move_cursor_vertical(1);
                None
            }
            KeyCode::Delete => {
                let cursor = self.buffer.cursor();
                // If cursor is at marker start, delete the entire marker
                if let Some(marker_idx) = self.paste_markers.iter().position(|m| cursor == m.start) {
                    let m = &self.paste_markers[marker_idx];
                    let badge_len = m.end - m.start;
                    self.buffer.replace_range(m.start, m.end, "");
                    self.shift_marker_positions(m.start, -(badge_len as isize));
                    self.paste_markers.remove(marker_idx);
                    self.desired_col = None;
                    self.update_suggestions();
                    self.scroll_to_cursor();
                    return None;
                }
                self.buffer.delete();
                self.shift_marker_positions(cursor, -1);
                self.desired_col = None;
                self.update_suggestions();
                self.scroll_to_cursor();
                None
            }
            _ => None,
        }
    }

    pub(crate) fn handle_normal_key(&mut self, key: KeyEvent) -> Option<AppEvent> {
        let smode = ShortcutMode::Normal;
        if let Some(action) = self.shortcut_engine.resolve(&key, smode) {
            return self.handle_action(action, &key);
        }

        match key.code {
            KeyCode::Char('h') | KeyCode::Left => {
                self.buffer.move_left();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('l') | KeyCode::Right => {
                self.buffer.move_right();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('w') => {
                self.buffer.move_word_forward();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('b') => {
                self.buffer.move_word_backward();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('$') => {
                self.buffer.move_to_end();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('0') => {
                self.buffer.move_to_start();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('p') => {
                self.paste_from_clipboard();
                self.scroll_to_cursor();
                None
            }
            KeyCode::Up => {
                self.move_cursor_vertical(-1);
                None
            }
            KeyCode::Down => {
                self.move_cursor_vertical(1);
                None
            }
            _ => None,
        }
    }

    pub(crate) fn handle_visual_key(&mut self, key: KeyEvent) -> Option<AppEvent> {
        let smode = ShortcutMode::Visual;
        if let Some(action) = self.shortcut_engine.resolve(&key, smode) {
            return self.handle_action(action, &key);
        }

        match key.code {
            KeyCode::Char('h') | KeyCode::Left => {
                self.buffer.move_left();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('l') | KeyCode::Right => {
                self.buffer.move_right();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('w') => {
                self.buffer.move_word_forward();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('b') => {
                self.buffer.move_word_backward();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('$') => {
                self.buffer.move_to_end();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char('0') => {
                self.buffer.move_to_start();
                self.desired_col = None;
                self.scroll_to_cursor();
                None
            }
            KeyCode::Up => {
                self.move_cursor_vertical(-1);
                None
            }
            KeyCode::Down => {
                self.move_cursor_vertical(1);
                None
            }
            KeyCode::Char('y') => {
                if let Some(text) = self.buffer.get_selected_text() {
                    let _ = clipboard_copy(&text);
                }
                self.set_mode(TuiMode::Normal);
                None
            }
            KeyCode::Char('d') | KeyCode::Char('x') => {
                self.buffer.delete_selection();
self.set_mode(TuiMode::Normal);
                self.scroll_to_cursor();
                None
            }
            KeyCode::Char(':') => {
                self.set_mode(TuiMode::Command);
                None
            }
            _ => None,
        }
    }

}
