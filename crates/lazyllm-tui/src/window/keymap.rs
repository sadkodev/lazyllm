//! One keymap for every window, so all of them navigate the same way.
//!
//! | keys                         | action                                  |
//! |------------------------------|-----------------------------------------|
//! | `j` `k` `↓` `↑`              | move the cursor                         |
//! | `Ctrl-d` `Ctrl-u`            | half page                               |
//! | `PgDn` `PgUp` `Ctrl-f` `Ctrl-b` | page                                 |
//! | `g` `Home` / `G` `End`       | top / bottom (bottom = follow new lines)|
//! | `Tab` `l` `→` / `S-Tab` `h` `←` | next / previous section              |
//! | `z`                          | zoom the focused section (toggle)       |
//! | `v` `V`                      | start / stop selecting lines            |
//! | `y`                          | copy the selection, or the whole section|
//! | `Esc`                        | leave selection → unzoom → close        |
//! | `q`                          | close                                   |

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Down,
    Up,
    HalfDown,
    HalfUp,
    PageDown,
    PageUp,
    Top,
    Bottom,
    NextSection,
    PrevSection,
    Zoom,
    Visual,
    Yank,
    Back,
    Close,
}

pub fn nav_for(key: KeyEvent) -> Option<Nav> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    if key.modifiers.contains(KeyModifiers::ALT) {
        return None;
    }
    Some(match key.code {
        KeyCode::Char('d') if ctrl => Nav::HalfDown,
        KeyCode::Char('u') if ctrl => Nav::HalfUp,
        KeyCode::Char('f') if ctrl => Nav::PageDown,
        KeyCode::Char('b') if ctrl => Nav::PageUp,
        _ if ctrl => return None,
        KeyCode::Char('j') | KeyCode::Down => Nav::Down,
        KeyCode::Char('k') | KeyCode::Up => Nav::Up,
        KeyCode::PageDown => Nav::PageDown,
        KeyCode::PageUp => Nav::PageUp,
        KeyCode::Char('g') | KeyCode::Home => Nav::Top,
        KeyCode::Char('G') | KeyCode::End => Nav::Bottom,
        KeyCode::Tab | KeyCode::Char('l') | KeyCode::Right => Nav::NextSection,
        KeyCode::BackTab | KeyCode::Char('h') | KeyCode::Left => Nav::PrevSection,
        KeyCode::Char('z') => Nav::Zoom,
        KeyCode::Char('v' | 'V') => Nav::Visual,
        KeyCode::Char('y') => Nav::Yank,
        KeyCode::Esc => Nav::Back,
        KeyCode::Char('q') => Nav::Close,
        _ => return None,
    })
}

/// Short hint shown on a window's bottom border.
pub const HINT: &str = "j/k move · Tab section · z zoom · v select · y copy · q close";
pub const HINT_SINGLE: &str = "j/k move · v select · y copy · q close";
