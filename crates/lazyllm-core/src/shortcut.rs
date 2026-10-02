use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutAction {
    Quit,
    EnterInsert,
    EnterNormal,
    EnterVisual,
    EnterVisualLinewise,
    EnterCommand,
    SendMessage,
    NewLine,
    ClearChat,
    ShowHelp,
    OpenModelPicker,
    OpenSessions,
    OpenSearch,
    OpenActionMenu,
    OpenShortcutEditor,
    CursorUp,
    CursorDown,
    CursorLeft,
    CursorRight,
    WordForward,
    WordBackward,
    LineStart,
    LineEnd,
    ToggleLinewise,
    StartSelection,
    CopySelection,
    JumpNextMatch,
    JumpPrevMatch,
    NextAgentMode, // NEW: Cycle Plan → Build → Explore → Normal
}

impl ShortcutAction {
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Quit => "Quit",
            Self::EnterInsert => "Enter Insert",
            Self::EnterNormal => "Enter Normal",
            Self::EnterVisual => "Enter Visual",
            Self::EnterVisualLinewise => "Enter Visual (Line)",
            Self::EnterCommand => "Enter Command",
            Self::SendMessage => "Send Message",
            Self::NewLine => "New Line",
            Self::ClearChat => "Clear Chat",
            Self::ShowHelp => "Show Help",
            Self::OpenModelPicker => "Open Model Picker",
            Self::OpenSessions => "Open Sessions",
            Self::OpenSearch => "Open Search",
            Self::OpenActionMenu => "Open Action Menu",
            Self::OpenShortcutEditor => "Edit Shortcuts",
            Self::CursorUp => "Cursor Up",
            Self::CursorDown => "Cursor Down",
            Self::CursorLeft => "Cursor Left",
            Self::CursorRight => "Cursor Right",
            Self::WordForward => "Word Forward",
            Self::WordBackward => "Word Backward",
            Self::LineStart => "Line Start",
            Self::LineEnd => "Line End",
            Self::ToggleLinewise => "Toggle Line Selection",
            Self::StartSelection => "Start Selection",
            Self::CopySelection => "Copy Selection",
            Self::JumpNextMatch => "Jump Next Match",
            Self::JumpPrevMatch => "Jump Prev Match",
            Self::NextAgentMode => "Next Agent Mode",
        }
    }

    #[must_use]
    pub fn description(&self) -> &'static str {
        match self {
            Self::Quit => "Exit the application",
            Self::EnterInsert => "Switch to insert mode",
            Self::EnterNormal => "Switch to normal mode",
            Self::EnterVisual => "Switch to visual mode",
            Self::EnterVisualLinewise => "Switch to line-wise visual mode",
            Self::EnterCommand => "Switch to command mode",
            Self::SendMessage => "Send the current message",
            Self::NewLine => "Insert a new line",
            Self::ClearChat => "Clear the chat history",
            Self::ShowHelp => "Show the help screen",
            Self::OpenModelPicker => "Open the model picker",
            Self::OpenSessions => "Open session list",
            Self::OpenSearch => "Open search in visual mode",
            Self::OpenActionMenu => "Open the action menu",
            Self::OpenShortcutEditor => "Open shortcut editor",
            Self::CursorUp => "Move cursor up one line",
            Self::CursorDown => "Move cursor down one line",
            Self::CursorLeft => "Move cursor left one column",
            Self::CursorRight => "Move cursor right one column",
            Self::WordForward => "Move cursor to next word",
            Self::WordBackward => "Move cursor to previous word",
            Self::LineStart => "Move cursor to line start",
            Self::LineEnd => "Move cursor to line end",
            Self::ToggleLinewise => "Toggle line-wise selection",
            Self::StartSelection => "Start text selection at cursor",
            Self::CopySelection => "Copy selected text to clipboard",
            Self::JumpNextMatch => "Jump to next search match",
            Self::JumpPrevMatch => "Jump to previous search match",
            Self::NextAgentMode => "Cycle through Plan/Build/Explore modes",
        }
    }

    #[must_use]
    pub fn available_in_mode(&self, mode: crate::config::ShortcutMode) -> bool {
        use crate::config::ShortcutMode;
        match self {
            Self::Quit | Self::ShowHelp | Self::ClearChat | Self::OpenModelPicker
            | Self::OpenSessions | Self::OpenShortcutEditor | Self::NextAgentMode => mode == ShortcutMode::Normal,
            Self::EnterInsert | Self::EnterVisual | Self::EnterVisualLinewise | Self::EnterCommand => {
                mode == ShortcutMode::Normal
            }
            Self::EnterNormal => matches!(
                mode,
                ShortcutMode::Insert | ShortcutMode::Visual | ShortcutMode::Command
            ),
            Self::SendMessage => mode == ShortcutMode::Insert || mode == ShortcutMode::Command,
            Self::NewLine => mode == ShortcutMode::Insert,
            Self::OpenSearch | Self::OpenActionMenu | Self::CursorUp
            | Self::CursorDown | Self::CursorLeft | Self::CursorRight
            | Self::WordForward | Self::WordBackward | Self::LineStart | Self::LineEnd
            | Self::ToggleLinewise | Self::StartSelection | Self::CopySelection
            | Self::JumpNextMatch | Self::JumpPrevMatch => mode == ShortcutMode::Visual,
        }
    }

    #[must_use]
    pub fn all_for_mode(mode: crate::config::ShortcutMode) -> Vec<ShortcutAction> {
        use crate::config::ShortcutMode;
        match mode {
            ShortcutMode::Normal => {
                vec![Self::Quit, Self::EnterInsert, Self::EnterVisual, Self::EnterVisualLinewise, Self::EnterCommand, Self::ShowHelp, Self::ClearChat, Self::OpenModelPicker, Self::OpenSessions, Self::OpenShortcutEditor, Self::NextAgentMode]
            }
            ShortcutMode::Insert => {
                vec![Self::SendMessage, Self::NewLine, Self::EnterNormal, Self::OpenModelPicker]
            }
            ShortcutMode::Visual => {
                vec![Self::EnterNormal, Self::OpenSearch, Self::OpenActionMenu, Self::CursorUp, Self::CursorDown, Self::CursorLeft, Self::CursorRight, Self::WordForward, Self::WordBackward, Self::LineStart, Self::LineEnd, Self::ToggleLinewise, Self::StartSelection, Self::CopySelection, Self::JumpNextMatch, Self::JumpPrevMatch]
            }
            ShortcutMode::Command => {
                vec![Self::SendMessage, Self::EnterNormal]
            }
        }
    }
}

fn ctrl_char_to_letter(c: char) -> Option<char> {
    let code = c as u8;
    if (1..=26).contains(&code) {
        Some((b'a' + code - 1) as char)
    } else {
        None
    }
}

fn letter_to_ctrl_char(c: char) -> Option<char> {
    let lower = c.to_ascii_lowercase();
    if lower.is_ascii_lowercase() {
        Some((lower as u8 - b'a' + 1) as char)
    } else {
        None
    }
}

pub fn parse_shortcut(s: &str) -> Result<(KeyCode, KeyModifiers), String> {
    let parts: Vec<&str> = s.split('+').collect();
    let mut modifiers = KeyModifiers::NONE;
    let mut key_code = None;

    for part in parts {
        // Single-character keys preserve case (`v` vs `V`, `n` vs `N`).
        if part.chars().count() == 1 {
            key_code = Some(KeyCode::Char(part.chars().next().unwrap()));
            continue;
        }
        match part.to_lowercase().as_str() {
            "shift" => modifiers.insert(KeyModifiers::SHIFT),
            "ctrl" => modifiers.insert(KeyModifiers::CONTROL),
            "alt" => modifiers.insert(KeyModifiers::ALT),
            "super" => modifiers.insert(KeyModifiers::SUPER),
            "enter" => key_code = Some(KeyCode::Enter),
            "esc" => key_code = Some(KeyCode::Esc),
            "tab" => key_code = Some(KeyCode::Tab),
            "backspace" => key_code = Some(KeyCode::Backspace),
            "up" => key_code = Some(KeyCode::Up),
            "down" => key_code = Some(KeyCode::Down),
            "left" => key_code = Some(KeyCode::Left),
            "right" => key_code = Some(KeyCode::Right),
            "pageup" => key_code = Some(KeyCode::PageUp),
            "pagedown" => key_code = Some(KeyCode::PageDown),
            "home" => key_code = Some(KeyCode::Home),
            "end" => key_code = Some(KeyCode::End),
            "space" => key_code = Some(KeyCode::Char(' ')),
            _ => return Err(format!("Unknown key part: '{part}'")),
        }
    }

    let kc = key_code.ok_or_else(|| format!("No key code found in shortcut: '{s}'"))?;
    Ok((kc, modifiers))
}

#[must_use]
pub fn key_event_to_string(key: &KeyEvent) -> String {
    let mut parts = Vec::new();
    let is_ctrl_char = matches!(key.code, KeyCode::Char(c) if (c as u8) >= 1 && (c as u8) <= 26);

    if key.modifiers.contains(KeyModifiers::CONTROL) || is_ctrl_char {
        parts.push("Ctrl".to_string());
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        parts.push("Alt".to_string());
    }
    // Do not emit "Shift+" for an uppercase letter: the terminal already
    // encodes it as the uppercase char, and parse_shortcut preserves case.
    let is_uppercase_alpha = matches!(key.code, KeyCode::Char(c) if c.is_ascii_uppercase());
    if key.modifiers.contains(KeyModifiers::SHIFT) && !is_uppercase_alpha {
        parts.push("Shift".to_string());
    }
    if key.modifiers.contains(KeyModifiers::SUPER) {
        parts.push("Super".to_string());
    }
    match key.code {
        KeyCode::Char(' ') => parts.push("Space".to_string()),
        KeyCode::Char(c) if is_ctrl_char => {
            if let Some(letter) = ctrl_char_to_letter(c) {
                parts.push(letter.to_string());
            } else {
                parts.push(c.to_string());
            }
        }
        KeyCode::Char(c) => parts.push(c.to_string()),
        KeyCode::Enter => parts.push("Enter".to_string()),
        KeyCode::Esc => parts.push("Esc".to_string()),
        KeyCode::Tab => parts.push("Tab".to_string()),
        KeyCode::Backspace => parts.push("Backspace".to_string()),
        KeyCode::Up => parts.push("Up".to_string()),
        KeyCode::Down => parts.push("Down".to_string()),
        KeyCode::Left => parts.push("Left".to_string()),
        KeyCode::Right => parts.push("Right".to_string()),
        KeyCode::PageUp => parts.push("PageUp".to_string()),
        KeyCode::PageDown => parts.push("PageDown".to_string()),
        KeyCode::Home => parts.push("Home".to_string()),
        KeyCode::End => parts.push("End".to_string()),
        other => parts.push(format!("{other:?}")),
    }
    parts.join("+")
}

#[must_use]
pub fn key_event_matches_shortcut(key: &KeyEvent, shortcut_str: &str) -> bool {
    let Ok((expected_code, expected_mods)) = parse_shortcut(shortcut_str) else {
        return false;
    };

    // Exact match.
    if key.code == expected_code && key.modifiers == expected_mods {
        return true;
    }

    // Terminals encode uppercase letters inconsistently: `KeyCode::Char('V')`
    // may arrive with SHIFT or with NONE. For alphabetic keys, compare case
    // exactly but ignore the SHIFT modifier.
    if let (KeyCode::Char(actual), KeyCode::Char(expected)) = (key.code, expected_code)
        && actual == expected
        && actual.is_alphabetic()
        && (key.modifiers - KeyModifiers::SHIFT) == expected_mods
    {
        return true;
    }

    if expected_mods.contains(KeyModifiers::CONTROL)
        && let KeyCode::Char(expected_c) = expected_code
            && let Some(ctrl_char) = letter_to_ctrl_char(expected_c)
                && key.code == KeyCode::Char(ctrl_char) && key.modifiers == KeyModifiers::NONE {
                    return true;
                }

    if let KeyCode::Char(actual_c) = key.code
        && let Some(letter) = ctrl_char_to_letter(actual_c)
            && key.modifiers == KeyModifiers::NONE
                && expected_code == KeyCode::Char(letter) && expected_mods.contains(KeyModifiers::CONTROL) {
                    return true;
                }

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_simple_key() {
        let (code, mods) = parse_shortcut("q").unwrap();
        assert_eq!(code, KeyCode::Char('q'));
        assert_eq!(mods, KeyModifiers::NONE);
    }

    #[test]
    fn parse_ctrl_key() {
        let (code, mods) = parse_shortcut("Ctrl+l").unwrap();
        assert_eq!(code, KeyCode::Char('l'));
        assert!(mods.contains(KeyModifiers::CONTROL));
    }

    #[test]
    fn parse_shift_enter() {
        let (code, mods) = parse_shortcut("Shift+Enter").unwrap();
        assert_eq!(code, KeyCode::Enter);
        assert!(mods.contains(KeyModifiers::SHIFT));
    }

    #[test]
    fn parse_alt_enter() {
        let (code, mods) = parse_shortcut("Alt+Enter").unwrap();
        assert_eq!(code, KeyCode::Enter);
        assert!(mods.contains(KeyModifiers::ALT));
    }

    #[test]
    fn parse_esc() {
        let (code, mods) = parse_shortcut("Esc").unwrap();
        assert_eq!(code, KeyCode::Esc);
        assert_eq!(mods, KeyModifiers::NONE);
    }

    #[test]
    fn parse_fails_on_invalid() {
        assert!(parse_shortcut("InvalidKey").is_err());
    }

    #[test]
    fn key_event_matches_explicit_ctrl() {
        let key = KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL);
        assert!(key_event_matches_shortcut(&key, "Ctrl+l"));
        assert!(!key_event_matches_shortcut(&key, "Ctrl+k"));
    }

    #[test]
    fn key_event_matches_ctrl_char_format() {
        let ctrl_k_char = '\x0b';
        let key = KeyEvent::new(KeyCode::Char(ctrl_k_char), KeyModifiers::NONE);
        assert!(key_event_matches_shortcut(&key, "Ctrl+k"));
        assert!(key_event_matches_shortcut(&key, "Ctrl+K"));
        assert!(!key_event_matches_shortcut(&key, "Ctrl+l"));
    }

    #[test]
    fn key_event_matches_ctrl_l_char_format() {
        let ctrl_l_char = '\x0c';
        let key = KeyEvent::new(KeyCode::Char(ctrl_l_char), KeyModifiers::NONE);
        assert!(key_event_matches_shortcut(&key, "Ctrl+l"));
    }

    #[test]
    fn non_ctrl_char_does_not_match_ctrl_shortcut() {
        let key = KeyEvent::new(KeyCode::Char('k'), KeyModifiers::NONE);
        assert!(!key_event_matches_shortcut(&key, "Ctrl+k"));
    }

    #[test]
    fn roundtrip_key_event_to_string() {
        let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT);
        let s = key_event_to_string(&key);
        assert_eq!(s, "Shift+Enter");
        let (code, mods) = parse_shortcut(&s).unwrap();
        assert_eq!(code, KeyCode::Enter);
        assert!(mods.contains(KeyModifiers::SHIFT));
    }

    #[test]
    fn roundtrip_ctrl_char_to_string() {
        let ctrl_k_char = '\x0b';
        let key = KeyEvent::new(KeyCode::Char(ctrl_k_char), KeyModifiers::NONE);
        let s = key_event_to_string(&key);
        assert_eq!(s, "Ctrl+k");
        assert!(key_event_matches_shortcut(&key, &s));
    }

    #[test]
    fn ctrl_char_conversion() {
        assert_eq!(ctrl_char_to_letter('\x01'), Some('a'));
        assert_eq!(ctrl_char_to_letter('\x0b'), Some('k'));
        assert_eq!(ctrl_char_to_letter('\x0c'), Some('l'));
        assert_eq!(ctrl_char_to_letter('\x1a'), Some('z'));
        assert_eq!(ctrl_char_to_letter('a'), None);
        assert_eq!(letter_to_ctrl_char('a'), Some('\x01'));
        assert_eq!(letter_to_ctrl_char('k'), Some('\x0b'));
        assert_eq!(letter_to_ctrl_char('z'), Some('\x1a'));
    }
    #[test]
    fn parse_preserves_case_for_single_chars() {
        let (code, mods) = parse_shortcut("V").unwrap();
        assert_eq!(code, KeyCode::Char('V'));
        assert_eq!(mods, KeyModifiers::NONE);

        let (code, mods) = parse_shortcut("v").unwrap();
        assert_eq!(code, KeyCode::Char('v'));
        assert_eq!(mods, KeyModifiers::NONE);

        let (code, _) = parse_shortcut("N").unwrap();
        assert_eq!(code, KeyCode::Char('N'));
    }

    #[test]
    fn uppercase_v_and_v_do_not_match_each_other() {
        let upper = KeyEvent::new(KeyCode::Char('V'), KeyModifiers::SHIFT);
        let lower = KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE);
        assert!(key_event_matches_shortcut(&upper, "V"));
        assert!(!key_event_matches_shortcut(&upper, "v"));
        assert!(key_event_matches_shortcut(&lower, "v"));
        assert!(!key_event_matches_shortcut(&lower, "V"));
    }

    #[test]
    fn uppercase_matches_with_or_without_shift() {
        // Terminals vary: some send Char('V') with NONE.
        let v_no_shift = KeyEvent::new(KeyCode::Char('V'), KeyModifiers::NONE);
        assert!(key_event_matches_shortcut(&v_no_shift, "V"));
    }

    #[test]
    fn roundtrip_uppercase_letter() {
        let key = KeyEvent::new(KeyCode::Char('V'), KeyModifiers::SHIFT);
        let s = key_event_to_string(&key);
        assert_eq!(s, "V");
        let (code, mods) = parse_shortcut(&s).unwrap();
        assert_eq!(code, KeyCode::Char('V'));
        assert_eq!(mods, KeyModifiers::NONE);
    }

    #[test]
    fn shift_enter_still_roundtrips() {
        let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT);
        assert_eq!(key_event_to_string(&key), "Shift+Enter");
    }

}
