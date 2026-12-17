//! Vim/Neovim-style navigation over the chat transcript.
//!
//! The chat is treated as a read-only buffer: `lines` are the plain-text rows
//! exactly as rendered (wrapped), positions are `(row, char index)`. This
//! module is pure — no rendering, no clipboard — so the whole grammar is unit
//! tested. `ChatArea` owns a [`Nav`] and feeds it keys; the returned
//! [`Outcome`] tells the TUI about side effects (clipboard, mode changes).
//!
//! Supported (counts work where vim allows them):
//! - motions: `h j k l` arrows, `w b e ge W B E gE`, `0 ^ $ g_`, `gg G {n}G`,
//!   `H M L`, `{ }`, `f F t T ; ,`, `]] [[` (next/prev message), `%`-less.
//! - view: `Ctrl-d Ctrl-u Ctrl-f Ctrl-b Ctrl-e Ctrl-y zz zt zb`.
//! - visual: `v V Ctrl-v` (toggle/switch), `o` (swap ends), `gv` (reselect).
//! - yank: `y{motion}`, `yy`/`Y`, `y` in visual, `"x` register prefix
//!   (accepted; everything goes to the system clipboard).
//! - text objects: `iw aw iW aW ip ap i" a" i' a' i\` a\` i( a( ib ab i[ a[
//!   i{ a{ iB aB i< a<` and `im am` (current chat message).
//! - search: `/ ?` (prompt), `n N`, `* #` (word under cursor).
//! - leave: `Esc` (drops selection, then leaves), `q`, `i`/`a` (to prompt),
//!   `:` (command line), `p`/`P` (paste last yank into the prompt).

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// A position in the buffer: row and *character* index within the row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub row: usize,
    pub col: usize,
}

impl Pos {
    pub const fn new(row: usize, col: usize) -> Self {
        Self { row, col }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisualKind {
    Char,
    Line,
    Block,
}

/// A selected/yanked region. `Chars` ends are inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Chars { start: Pos, end: Pos },
    Lines { start: usize, end: usize },
    Block { top: usize, bottom: usize, left: usize, right: usize },
}

impl Region {
    /// Selected char range `[s, e)` on `row` (whose length is `len`), if any.
    pub fn cols_on_row(&self, row: usize, len: usize) -> Option<(usize, usize)> {
        match *self {
            Region::Chars { start, end } => {
                if row < start.row || row > end.row {
                    return None;
                }
                let s = if row == start.row { start.col } else { 0 };
                let e = if row == end.row { end.col + 1 } else { len.max(1) };
                Some((s, e.max(s + 1)))
            }
            Region::Lines { start, end } => {
                (row >= start && row <= end).then_some((0, len.max(1)))
            }
            Region::Block { top, bottom, left, right } => {
                (row >= top && row <= bottom).then_some((left, right + 1))
            }
        }
    }

    pub fn rows(&self) -> (usize, usize) {
        match *self {
            Region::Chars { start, end } => (start.row, end.row),
            Region::Lines { start, end } => (start, end),
            Region::Block { top, bottom, .. } => (top, bottom),
        }
    }

    /// First position of the region (where the cursor lands after a yank).
    pub fn start(&self) -> Pos {
        match *self {
            Region::Chars { start, .. } => start,
            Region::Lines { start, .. } => Pos::new(start, 0),
            Region::Block { top, left, .. } => Pos::new(top, left),
        }
    }

    /// Plain text of the region.
    pub fn text(&self, lines: &[String]) -> String {
        if lines.is_empty() {
            return String::new();
        }
        let (top, bottom) = self.rows();
        let bottom = bottom.min(lines.len().saturating_sub(1));
        let mut out: Vec<String> = Vec::new();
        for row in top..=bottom {
            let line = &lines[row];
            let len = line.chars().count();
            let piece = match self {
                Region::Lines { .. } => line.clone(),
                _ => {
                    let (s, e) = self.cols_on_row(row, len).unwrap_or((0, 0));
                    line.chars().skip(s).take(e.saturating_sub(s)).collect()
                }
            };
            out.push(piece);
        }
        out.join("\n")
    }
}

/// Read-only view of the buffer for one key press.
pub struct BufView<'a> {
    pub lines: &'a [String],
    /// Rows visible in the chat viewport.
    pub height: usize,
    /// First row of each chat message (header row), ascending.
    pub message_starts: &'a [usize],
}

/// Side effect requested by a key press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// State changed (or key swallowed); nothing else to do.
    Handled,
    /// Copy this text to the clipboard / unnamed register.
    Yank { text: String, lines: usize },
    /// Paste the last yank into the prompt.
    Put,
    /// Leave chat navigation (back to the TUI's Normal mode).
    Exit,
    /// Leave and start typing in the prompt.
    Insert,
    /// Leave and open the `:` command line.
    Command,
    /// Open the search prompt.
    Search,
    /// Search for this literal word.
    SearchWord(String),
    NextMatch,
    PrevMatch,
    /// Open the selection action menu (explain, copy, ...).
    ActionMenu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FindKind {
    F,
    BigF,
    T,
    BigT,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Pending {
    #[default]
    None,
    /// After `g`.
    G,
    /// After `z`.
    Z,
    /// After `"` (register name follows).
    Register,
    /// After `]` / `[`.
    Bracket { forward: bool },
    /// Waiting for the char of `f F t T`.
    Find(FindKind),
    /// After `i` / `a` in visual or operator-pending mode.
    Object { around: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MotionKind {
    Exclusive,
    Inclusive,
    Linewise,
}

/// Cursor, selection and key-parser state for chat navigation.
#[derive(Clone, Debug, Default)]
pub struct Nav {
    pub cursor: Pos,
    /// Column `j`/`k` try to return to (`usize::MAX` after `$`).
    pub want_col: usize,
    pub anchor: Option<Pos>,
    pub visual: Option<VisualKind>,
    /// First visible row.
    pub view_top: usize,
    last_visual: Option<(Pos, Pos, VisualKind)>,
    pending: Pending,
    /// `y` operator waiting for a motion.
    op_yank: bool,
    count: Option<usize>,
    last_find: Option<(FindKind, char)>,
    /// Typed-so-far command, like vim's `showcmd`.
    pub showcmd: String,
}

/// Rows kept between the cursor and the viewport edge.
const SCROLLOFF: usize = 2;

impl Nav {
    pub fn new(cursor: Pos, view_top: usize) -> Self {
        Self { cursor, want_col: cursor.col, view_top, ..Self::default() }
    }

    pub fn start_visual(&mut self, kind: VisualKind) {
        self.anchor = Some(self.cursor);
        self.visual = Some(kind);
    }

    /// Current selection, if visual mode is active.
    pub fn selection(&self, lines: &[String]) -> Option<Region> {
        let kind = self.visual?;
        let a = self.anchor?;
        let c = self.cursor;
        let (s, e) = if a <= c { (a, c) } else { (c, a) };
        Some(match kind {
            VisualKind::Char => Region::Chars { start: s, end: clamp_inclusive(lines, e) },
            VisualKind::Line => Region::Lines { start: s.row, end: e.row },
            VisualKind::Block => Region::Block {
                top: s.row,
                bottom: e.row,
                left: a.col.min(c.col),
                right: a.col.max(c.col),
            },
        })
    }

    pub fn mode_label(&self) -> &'static str {
        match self.visual {
            None => "CHAT",
            Some(VisualKind::Char) => "VISUAL",
            Some(VisualKind::Line) => "V-LINE",
            Some(VisualKind::Block) => "V-BLOCK",
        }
    }

    fn reset_pending(&mut self) {
        self.pending = Pending::None;
        self.op_yank = false;
        self.count = None;
        self.showcmd.clear();
    }

    fn exit_visual(&mut self) {
        if let (Some(kind), Some(anchor)) = (self.visual, self.anchor) {
            self.last_visual = Some((anchor, self.cursor, kind));
        }
        self.visual = None;
        self.anchor = None;
    }

    fn take_count(&mut self) -> usize {
        self.count.take().unwrap_or(1).max(1)
    }

    /// Keep the cursor inside the buffer and the viewport around it.
    pub fn clamp(&mut self, v: &BufView) {
        let n = v.lines.len();
        if n == 0 {
            self.cursor = Pos::default();
            self.view_top = 0;
            return;
        }
        self.cursor.row = self.cursor.row.min(n - 1);
        self.cursor.col = self.cursor.col.min(last_col(v.lines, self.cursor.row));
        if let Some(a) = self.anchor.as_mut() {
            a.row = a.row.min(n - 1);
        }
        self.follow_cursor(v);
    }

    fn follow_cursor(&mut self, v: &BufView) {
        let h = v.height.max(1);
        let so = SCROLLOFF.min(h.saturating_sub(1) / 2);
        let row = self.cursor.row;
        if row < self.view_top + so {
            self.view_top = row.saturating_sub(so);
        } else if row + so >= self.view_top + h {
            self.view_top = row + so + 1 - h;
        }
        self.view_top = self.view_top.min(v.lines.len().saturating_sub(h));
    }

    fn set_cursor(&mut self, p: Pos, v: &BufView, keep_want: bool) {
        self.cursor = Pos::new(p.row, p.col.min(last_col(v.lines, p.row)));
        if !keep_want {
            self.want_col = self.cursor.col;
        }
    }

    /// Handle one key. Never panics on an empty buffer.
    pub fn handle_key(&mut self, key: KeyEvent, v: &BufView) -> Outcome {
        let out = self.dispatch(key, v);
        self.clamp(v);
        out
    }

    fn dispatch(&mut self, key: KeyEvent, v: &BufView) -> Outcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        // Esc always cancels a half-typed command first.
        if key.code == KeyCode::Esc {
            let had_pending = self.pending != Pending::None || self.op_yank || self.count.is_some();
            self.reset_pending();
            if had_pending {
                return Outcome::Handled;
            }
            if self.visual.is_some() {
                self.exit_visual();
                return Outcome::Handled;
            }
            return Outcome::Exit;
        }

        let ch = match key.code {
            KeyCode::Char(c) => Some(c),
            _ => None,
        };

        // Multi-key states.
        match self.pending {
            Pending::None => {}
            Pending::Register => {
                // `"x` — accept any register name; all yanks hit the clipboard.
                self.pending = Pending::None;
                if let Some(c) = ch {
                    self.showcmd.push(c);
                }
                return Outcome::Handled;
            }
            Pending::Find(kind) => {
                self.pending = Pending::None;
                let Some(c) = ch else {
                    self.reset_pending();
                    return Outcome::Handled;
                };
                self.last_find = Some((kind, c));
                let count = self.take_count();
                let target = repeat(count, self.cursor, |p| find_in_line(v.lines, p, kind, c));
                let incl = if matches!(kind, FindKind::F | FindKind::T) {
                    MotionKind::Inclusive
                } else {
                    MotionKind::Exclusive
                };
                return self.apply_motion(target, incl, v);
            }
            Pending::G => {
                self.pending = Pending::None;
                return self.g_command(ch, v);
            }
            Pending::Z => {
                self.pending = Pending::None;
                let h = v.height.max(1);
                let row = self.cursor.row;
                let so = SCROLLOFF.min(h.saturating_sub(1) / 2);
                match ch {
                    Some('z') => self.view_top = row.saturating_sub(h / 2),
                    Some('t') => self.view_top = row.saturating_sub(so),
                    Some('b') => self.view_top = (row + so + 1).saturating_sub(h),
                    _ => {}
                }
                self.view_top = self.view_top.min(v.lines.len().saturating_sub(h));
                self.reset_pending();
                return Outcome::Handled;
            }
            Pending::Bracket { forward } => {
                self.pending = Pending::None;
                let expected = if forward { ']' } else { '[' };
                if ch != Some(expected) {
                    self.reset_pending();
                    return Outcome::Handled;
                }
                let count = self.take_count();
                let target = repeat(count, self.cursor, |p| {
                    message_jump(v.message_starts, p.row, forward).map(|r| Pos::new(r, 0))
                });
                return self.apply_motion(target, MotionKind::Linewise, v);
            }
            Pending::Object { around } => {
                self.pending = Pending::None;
                let region = ch.and_then(|c| text_object(v, self.cursor, c, around));
                return self.apply_object(region, v);
            }
        }

        // Counts (`0` is a motion unless a count is being typed).
        if let Some(d @ '0'..='9') = ch {
            if !ctrl && (d != '0' || self.count.is_some()) {
                let digit = d as usize - '0' as usize;
                self.count = Some(self.count.unwrap_or(0).saturating_mul(10).saturating_add(digit));
                self.showcmd.push(d);
                return Outcome::Handled;
            }
        }

        if ctrl {
            return self.ctrl_command(key.code, v);
        }

        let in_op = self.op_yank;
        let in_visual = self.visual.is_some();
        let lines = v.lines;
        let cur = self.cursor;

        // Keys valid in any state that take more input.
        match ch {
            Some('g') => return self.push_pending(Pending::G, 'g'),
            Some('z') if !in_op => return self.push_pending(Pending::Z, 'z'),
            Some('"') if !in_op => return self.push_pending(Pending::Register, '"'),
            Some(']') => return self.push_pending(Pending::Bracket { forward: true }, ']'),
            Some('[') => return self.push_pending(Pending::Bracket { forward: false }, '['),
            Some(c @ ('f' | 'F' | 't' | 'T')) => {
                let kind = match c {
                    'f' => FindKind::F,
                    'F' => FindKind::BigF,
                    't' => FindKind::T,
                    _ => FindKind::BigT,
                };
                return self.push_pending(Pending::Find(kind), c);
            }
            Some(c @ ('i' | 'a')) if in_op || in_visual => {
                return self.push_pending(Pending::Object { around: c == 'a' }, c);
            }
            _ => {}
        }

        // Motions.
        let motion: Option<(Option<Pos>, MotionKind, bool)> = match key.code {
            KeyCode::Char('h') | KeyCode::Left | KeyCode::Backspace => {
                let n = self.take_count();
                Some((Some(Pos::new(cur.row, cur.col.saturating_sub(n))), MotionKind::Exclusive, false))
            }
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Char(' ') => {
                let n = self.take_count();
                let max = if in_op { line_len(lines, cur.row) } else { last_col(lines, cur.row) };
                Some((Some(Pos::new(cur.row, (cur.col + n).min(max))), MotionKind::Exclusive, false))
            }
            KeyCode::Char('j') | KeyCode::Down | KeyCode::Enter if !in_visual || key.code != KeyCode::Enter => {
                let n = self.take_count();
                let row = (cur.row + n).min(lines.len().saturating_sub(1));
                Some((Some(Pos::new(row, self.want_col)), MotionKind::Linewise, true))
            }
            KeyCode::Char('k') | KeyCode::Up => {
                let n = self.take_count();
                Some((Some(Pos::new(cur.row.saturating_sub(n), self.want_col)), MotionKind::Linewise, true))
            }
            KeyCode::Char(c @ ('w' | 'W')) => {
                let n = self.take_count();
                let big = c == 'W';
                let mut p = repeat(n, cur, |p| Some(word_forward(lines, p, big)));
                // `yw` on the last word of a line stops at the line end.
                if in_op {
                    if let Some(t) = p {
                        if t.row > cur.row {
                            p = Some(Pos::new(cur.row, line_len(lines, cur.row)));
                        }
                    }
                }
                Some((p, MotionKind::Exclusive, false))
            }
            KeyCode::Char(c @ ('b' | 'B')) => {
                let n = self.take_count();
                Some((repeat(n, cur, |p| Some(word_backward(lines, p, c == 'B'))), MotionKind::Exclusive, false))
            }
            KeyCode::Char(c @ ('e' | 'E')) => {
                let n = self.take_count();
                Some((repeat(n, cur, |p| Some(word_end(lines, p, c == 'E'))), MotionKind::Inclusive, false))
            }
            KeyCode::Char('0') | KeyCode::Home => Some((Some(Pos::new(cur.row, 0)), MotionKind::Exclusive, false)),
            KeyCode::Char('^') => Some((Some(first_non_blank(lines, cur.row)), MotionKind::Exclusive, false)),
            KeyCode::Char('$') | KeyCode::End => {
                let n = self.take_count();
                let row = (cur.row + n - 1).min(lines.len().saturating_sub(1));
                self.want_col = usize::MAX;
                Some((Some(Pos::new(row, last_col(lines, row))), MotionKind::Inclusive, true))
            }
            KeyCode::Char('G') => {
                let row = match self.count.take() {
                    Some(n) => n.max(1) - 1,
                    None => lines.len().saturating_sub(1),
                };
                let row = row.min(lines.len().saturating_sub(1));
                Some((Some(first_non_blank(lines, row)), MotionKind::Linewise, false))
            }
            KeyCode::Char(c @ ('H' | 'M' | 'L')) => {
                let h = v.height.max(1);
                let bottom = (self.view_top + h - 1).min(lines.len().saturating_sub(1));
                let n = self.count.take().unwrap_or(1).max(1) - 1;
                // Like vim, H/L stop `scrolloff` rows from the edge unless
                // the buffer itself ends there.
                let so = SCROLLOFF.min(h.saturating_sub(1) / 2);
                let top_gap = if self.view_top == 0 { n } else { n.max(so) };
                let last = lines.len().saturating_sub(1);
                let bottom_gap = if bottom == last { n } else { n.max(so) };
                let row = match c {
                    'H' => (self.view_top + top_gap).min(bottom),
                    'L' => bottom.saturating_sub(bottom_gap).max(self.view_top),
                    _ => self.view_top + (bottom - self.view_top) / 2,
                };
                Some((Some(first_non_blank(lines, row)), MotionKind::Linewise, false))
            }
            KeyCode::Char('}') => {
                let n = self.take_count();
                Some((repeat(n, cur, |p| Some(paragraph(lines, p, true))), MotionKind::Exclusive, false))
            }
            KeyCode::Char('{') => {
                let n = self.take_count();
                Some((repeat(n, cur, |p| Some(paragraph(lines, p, false))), MotionKind::Exclusive, false))
            }
            KeyCode::Char(c @ (';' | ',')) => match self.last_find {
                Some((kind, fc)) => {
                    let kind = if c == ',' { reverse_find(kind) } else { kind };
                    let n = self.take_count();
                    // Repeating `t`/`T` must not get stuck on the same char.
                    let p = repeat(n, cur, |p| {
                        let start = match kind {
                            FindKind::T => Pos::new(p.row, p.col + 1),
                            FindKind::BigT => Pos::new(p.row, p.col.saturating_sub(1)),
                            _ => p,
                        };
                        find_in_line(lines, start, kind, fc)
                    });
                    let mk = if matches!(kind, FindKind::F | FindKind::T) {
                        MotionKind::Inclusive
                    } else {
                        MotionKind::Exclusive
                    };
                    Some((p, mk, false))
                }
                None => Some((None, MotionKind::Exclusive, false)),
            },
            _ => None,
        };
        if let Some((target, kind, keep_want)) = motion {
            return self.apply_motion_with(target, kind, v, keep_want);
        }

        // Operator-pending: only `y` (as `yy`) and motions are valid here.
        if in_op {
            if ch == Some('y') {
                let n = self.take_count();
                let end = (cur.row + n - 1).min(lines.len().saturating_sub(1));
                return self.finish_yank(Region::Lines { start: cur.row, end }, v);
            }
            self.reset_pending();
            return Outcome::Handled;
        }

        let out = match ch {
            Some('v') => {
                self.toggle_visual(VisualKind::Char);
                Outcome::Handled
            }
            Some('V') => {
                self.toggle_visual(VisualKind::Line);
                Outcome::Handled
            }
            Some('o') | Some('O') if in_visual => {
                if let Some(a) = self.anchor {
                    self.anchor = Some(self.cursor);
                    self.cursor = a;
                    self.want_col = a.col;
                }
                Outcome::Handled
            }
            Some('y') if in_visual => match self.selection(lines) {
                Some(region) => self.finish_yank(region, v),
                None => Outcome::Handled,
            },
            Some('Y') if in_visual => match self.selection(lines) {
                Some(region) => {
                    let (s, e) = region.rows();
                    self.finish_yank(Region::Lines { start: s, end: e }, v)
                }
                None => Outcome::Handled,
            },
            Some('y') => {
                self.op_yank = true;
                self.showcmd.push('y');
                return Outcome::Handled;
            }
            Some('Y') => {
                let n = self.take_count();
                let end = (cur.row + n - 1).min(lines.len().saturating_sub(1));
                self.finish_yank(Region::Lines { start: cur.row, end }, v)
            }
            Some('n') => Outcome::NextMatch,
            Some('N') => Outcome::PrevMatch,
            Some('*' | '#') => match word_under_cursor(lines, cur) {
                Some(w) => Outcome::SearchWord(w),
                None => Outcome::Handled,
            },
            Some('/') | Some('?') => Outcome::Search,
            Some('p') | Some('P') => Outcome::Put,
            Some('i') | Some('a') | Some('I') | Some('A') => Outcome::Insert,
            Some(':') => Outcome::Command,
            Some('q') => Outcome::Exit,
            _ if key.code == KeyCode::Enter && in_visual => Outcome::ActionMenu,
            _ => Outcome::Handled,
        };
        self.reset_pending();
        out
    }

    fn push_pending(&mut self, p: Pending, c: char) -> Outcome {
        self.pending = p;
        self.showcmd.push(c);
        Outcome::Handled
    }

    fn toggle_visual(&mut self, kind: VisualKind) {
        match self.visual {
            Some(k) if k == kind => self.exit_visual(),
            Some(_) => self.visual = Some(kind),
            None => self.start_visual(kind),
        }
    }

    fn g_command(&mut self, ch: Option<char>, v: &BufView) -> Outcome {
        let lines = v.lines;
        let cur = self.cursor;
        match ch {
            Some('g') => {
                let row = self.count.take().map_or(0, |n| n.max(1) - 1);
                let row = row.min(lines.len().saturating_sub(1));
                self.apply_motion(Some(first_non_blank(lines, row)), MotionKind::Linewise, v)
            }
            Some(c @ ('e' | 'E')) => {
                let n = self.take_count();
                let p = repeat(n, cur, |p| Some(word_end_backward(lines, p, c == 'E')));
                self.apply_motion(p, MotionKind::Inclusive, v)
            }
            Some('_') => {
                let n = self.take_count();
                let row = (cur.row + n - 1).min(lines.len().saturating_sub(1));
                self.apply_motion(Some(last_non_blank(lines, row)), MotionKind::Inclusive, v)
            }
            Some('v') if !self.op_yank => {
                if let Some((a, c, kind)) = self.last_visual {
                    self.anchor = Some(a);
                    self.cursor = c;
                    self.visual = Some(kind);
                }
                self.reset_pending();
                Outcome::Handled
            }
            _ => {
                self.reset_pending();
                Outcome::Handled
            }
        }
    }

    fn ctrl_command(&mut self, code: KeyCode, v: &BufView) -> Outcome {
        let h = v.height.max(1);
        let n = v.lines.len();
        let max_top = n.saturating_sub(h);
        match code {
            KeyCode::Char('v') => {
                self.toggle_visual(VisualKind::Block);
            }
            KeyCode::Char(c @ ('d' | 'u' | 'f' | 'b')) => {
                let step = if matches!(c, 'd' | 'u') { (h / 2).max(1) } else { h.saturating_sub(2).max(1) };
                let down = matches!(c, 'd' | 'f');
                let row = if down {
                    (self.cursor.row + step).min(n.saturating_sub(1))
                } else {
                    self.cursor.row.saturating_sub(step)
                };
                self.view_top = if down { (self.view_top + step).min(max_top) } else { self.view_top.saturating_sub(step) };
                let p = Pos::new(row, self.want_col);
                self.set_cursor(p, v, true);
            }
            KeyCode::Char(c @ ('e' | 'y')) => {
                let step = self.take_count();
                self.view_top = if c == 'e' { (self.view_top + step).min(max_top) } else { self.view_top.saturating_sub(step) };
                // Drag the cursor along so it stays on screen (inside the
                // scrolloff band, or `follow_cursor` would undo the scroll).
                let so = SCROLLOFF.min(h.saturating_sub(1) / 2);
                let lo = if self.view_top == 0 { 0 } else { self.view_top + so };
                let bottom = (self.view_top + h).saturating_sub(1);
                let hi = if bottom + 1 >= n { bottom } else { bottom.saturating_sub(so) };
                let row = self.cursor.row.clamp(lo, hi.max(lo));
                let p = Pos::new(row.min(n.saturating_sub(1)), self.want_col);
                self.set_cursor(p, v, true);
                self.reset_pending();
                return Outcome::Handled;
            }
            _ => {}
        }
        self.reset_pending();
        Outcome::Handled
    }

    fn apply_motion(&mut self, target: Option<Pos>, kind: MotionKind, v: &BufView) -> Outcome {
        self.apply_motion_with(target, kind, v, false)
    }

    fn apply_motion_with(&mut self, target: Option<Pos>, kind: MotionKind, v: &BufView, keep_want: bool) -> Outcome {
        let Some(target) = target else {
            self.reset_pending();
            return Outcome::Handled;
        };
        if self.op_yank {
            let from = self.cursor;
            let region = motion_region(v.lines, from, target, kind);
            return match region {
                Some(r) => self.finish_yank(r, v),
                None => {
                    self.reset_pending();
                    Outcome::Handled
                }
            };
        }
        // j/k/$ keep `want_col` so the column survives short lines.
        self.set_cursor(target, v, keep_want);
        self.reset_pending();
        Outcome::Handled
    }

    fn apply_object(&mut self, region: Option<Region>, v: &BufView) -> Outcome {
        let Some(region) = region else {
            self.reset_pending();
            return Outcome::Handled;
        };
        if self.op_yank {
            return self.finish_yank(region, v);
        }
        // Visual: select the object.
        match region {
            Region::Chars { start, end } => {
                self.anchor = Some(start);
                self.cursor = end;
                if self.visual == Some(VisualKind::Block) || self.visual.is_none() {
                    self.visual = Some(VisualKind::Char);
                }
            }
            Region::Lines { start, end } => {
                self.anchor = Some(Pos::new(start, 0));
                self.cursor = Pos::new(end, 0);
                self.visual = Some(VisualKind::Line);
            }
            Region::Block { .. } => {}
        }
        self.want_col = self.cursor.col;
        self.reset_pending();
        Outcome::Handled
    }

    fn finish_yank(&mut self, region: Region, v: &BufView) -> Outcome {
        let text = region.text(v.lines);
        let (s, e) = region.rows();
        self.exit_visual();
        self.set_cursor(region.start(), v, false);
        self.reset_pending();
        Outcome::Yank { text, lines: e - s + 1 }
    }
}

// ── buffer helpers ──────────────────────────────────────────────────────────

fn line_len(lines: &[String], row: usize) -> usize {
    lines.get(row).map_or(0, |l| l.chars().count())
}

fn last_col(lines: &[String], row: usize) -> usize {
    line_len(lines, row).saturating_sub(1)
}

/// Inclusive end positions may sit on a line end (e.g. after `$` on an empty
/// line); keep them on a real char.
fn clamp_inclusive(lines: &[String], p: Pos) -> Pos {
    Pos::new(p.row, p.col.min(last_col(lines, p.row)))
}

fn line_chars(lines: &[String], row: usize) -> Vec<char> {
    lines.get(row).map_or_else(Vec::new, |l| l.chars().collect())
}

/// Char at `p`, with `'\n'` standing for the end of the line.
fn ch_at(lines: &[String], p: Pos) -> char {
    lines
        .get(p.row)
        .and_then(|l| l.chars().nth(p.col))
        .unwrap_or('\n')
}

fn class(c: char, big: bool) -> u8 {
    if c == '\n' || c.is_whitespace() {
        0
    } else if big || c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

fn is_empty_line(lines: &[String], row: usize) -> bool {
    line_len(lines, row) == 0
}

/// Next position in the char stream (line ends are a `'\n'` position).
fn step_fwd(lines: &[String], p: Pos) -> Option<Pos> {
    if p.col < line_len(lines, p.row) {
        Some(Pos::new(p.row, p.col + 1))
    } else if p.row + 1 < lines.len() {
        Some(Pos::new(p.row + 1, 0))
    } else {
        None
    }
}

fn step_back(lines: &[String], p: Pos) -> Option<Pos> {
    if p.col > 0 {
        Some(Pos::new(p.row, p.col - 1))
    } else if p.row > 0 {
        Some(Pos::new(p.row - 1, line_len(lines, p.row - 1)))
    } else {
        None
    }
}

fn word_forward(lines: &[String], start: Pos, big: bool) -> Pos {
    let mut p = start;
    let c0 = class(ch_at(lines, p), big);
    if c0 != 0 {
        loop {
            match step_fwd(lines, p) {
                Some(n) => {
                    p = n;
                    if class(ch_at(lines, p), big) != c0 {
                        break;
                    }
                }
                // End of buffer: stay on the line-end position so `yw`
                // includes the last char; cursor moves clamp it anyway.
                None => return p,
            }
        }
    }
    loop {
        if class(ch_at(lines, p), big) != 0 {
            return p;
        }
        if p != start && p.col == 0 && is_empty_line(lines, p.row) {
            return p;
        }
        match step_fwd(lines, p) {
            Some(n) => p = n,
            None => return p,
        }
    }
}

fn word_end(lines: &[String], start: Pos, big: bool) -> Pos {
    let Some(mut p) = step_fwd(lines, start) else { return start };
    while class(ch_at(lines, p), big) == 0 {
        match step_fwd(lines, p) {
            Some(n) => p = n,
            None => return clamp_inclusive(lines, start.max(p)),
        }
    }
    let c = class(ch_at(lines, p), big);
    while let Some(n) = step_fwd(lines, p) {
        if class(ch_at(lines, n), big) != c {
            break;
        }
        p = n;
    }
    p
}

fn word_backward(lines: &[String], start: Pos, big: bool) -> Pos {
    let Some(mut p) = step_back(lines, start) else { return start };
    while class(ch_at(lines, p), big) == 0 {
        if p.col == 0 && is_empty_line(lines, p.row) {
            return p;
        }
        match step_back(lines, p) {
            Some(n) => p = n,
            None => return Pos::default(),
        }
    }
    let c = class(ch_at(lines, p), big);
    while let Some(n) = step_back(lines, p) {
        if class(ch_at(lines, n), big) != c {
            break;
        }
        p = n;
    }
    p
}

fn word_end_backward(lines: &[String], start: Pos, big: bool) -> Pos {
    let mut p = start;
    let c0 = class(ch_at(lines, p), big);
    if c0 != 0 {
        loop {
            match step_back(lines, p) {
                Some(n) => {
                    p = n;
                    if class(ch_at(lines, p), big) != c0 {
                        break;
                    }
                }
                None => return Pos::default(),
            }
        }
    }
    while class(ch_at(lines, p), big) == 0 {
        if p != start && p.col == 0 && is_empty_line(lines, p.row) {
            return p;
        }
        match step_back(lines, p) {
            Some(n) => p = n,
            None => return Pos::default(),
        }
    }
    p
}

fn first_non_blank(lines: &[String], row: usize) -> Pos {
    let col = line_chars(lines, row).iter().position(|c| !c.is_whitespace()).unwrap_or(0);
    Pos::new(row, col)
}

fn last_non_blank(lines: &[String], row: usize) -> Pos {
    let chars = line_chars(lines, row);
    let col = chars.iter().rposition(|c| !c.is_whitespace()).unwrap_or(0);
    Pos::new(row, col)
}

fn is_blank_row(lines: &[String], row: usize) -> bool {
    lines.get(row).is_none_or(|l| l.trim().is_empty())
}

fn paragraph(lines: &[String], p: Pos, forward: bool) -> Pos {
    let n = lines.len();
    if n == 0 {
        return p;
    }
    // Leave the blank run the cursor is on, then stop at the next blank row.
    if forward {
        let mut r = p.row;
        while r + 1 < n && is_blank_row(lines, r) {
            r += 1;
        }
        while r + 1 < n {
            r += 1;
            if is_blank_row(lines, r) {
                return Pos::new(r, 0);
            }
        }
        Pos::new(n - 1, last_col(lines, n - 1))
    } else {
        let mut r = p.row;
        while r > 0 && is_blank_row(lines, r) {
            r -= 1;
        }
        while r > 0 {
            r -= 1;
            if is_blank_row(lines, r) {
                return Pos::new(r, 0);
            }
        }
        Pos::new(0, 0)
    }
}

fn find_in_line(lines: &[String], p: Pos, kind: FindKind, c: char) -> Option<Pos> {
    let chars = line_chars(lines, p.row);
    match kind {
        FindKind::F | FindKind::T => {
            let idx = chars.iter().enumerate().skip(p.col + 1).find(|(_, x)| **x == c)?.0;
            let col = if kind == FindKind::T { idx - 1 } else { idx };
            Some(Pos::new(p.row, col))
        }
        FindKind::BigF | FindKind::BigT => {
            let idx = chars.iter().take(p.col).rposition(|x| *x == c)?;
            let col = if kind == FindKind::BigT { idx + 1 } else { idx };
            Some(Pos::new(p.row, col))
        }
    }
}

fn reverse_find(k: FindKind) -> FindKind {
    match k {
        FindKind::F => FindKind::BigF,
        FindKind::BigF => FindKind::F,
        FindKind::T => FindKind::BigT,
        FindKind::BigT => FindKind::T,
    }
}

fn repeat(n: usize, start: Pos, mut f: impl FnMut(Pos) -> Option<Pos>) -> Option<Pos> {
    let mut p = start;
    let mut moved = false;
    for _ in 0..n.max(1) {
        match f(p) {
            Some(q) => {
                p = q;
                moved = true;
            }
            None => break,
        }
    }
    moved.then_some(p)
}

fn message_jump(starts: &[usize], row: usize, forward: bool) -> Option<usize> {
    if forward {
        starts.iter().copied().find(|&s| s > row)
    } else {
        starts.iter().rev().copied().find(|&s| s < row)
    }
}

/// Region covered by moving from `from` to `to` with a motion of `kind`.
fn motion_region(lines: &[String], from: Pos, to: Pos, kind: MotionKind) -> Option<Region> {
    let (s, e) = if from <= to { (from, to) } else { (to, from) };
    match kind {
        MotionKind::Linewise => Some(Region::Lines { start: s.row, end: e.row }),
        MotionKind::Inclusive => Some(Region::Chars { start: s, end: clamp_inclusive(lines, e) }),
        MotionKind::Exclusive => {
            if s == e {
                return None;
            }
            // Exclusive end: the char before `e`.
            let end = if e.col > 0 {
                Pos::new(e.row, e.col - 1)
            } else if e.row > s.row {
                Pos::new(e.row - 1, last_col(lines, e.row - 1))
            } else {
                return None;
            };
            Some(Region::Chars { start: s, end })
        }
    }
}

fn word_under_cursor(lines: &[String], p: Pos) -> Option<String> {
    let chars = line_chars(lines, p.row);
    // Like vim: the keyword under or after the cursor.
    let start = (p.col..chars.len()).find(|&i| class(chars[i], false) == 1)?;
    let mut s = start;
    while s > 0 && class(chars[s - 1], false) == 1 {
        s -= 1;
    }
    let mut e = start;
    while e + 1 < chars.len() && class(chars[e + 1], false) == 1 {
        e += 1;
    }
    Some(chars[s..=e].iter().collect())
}

/// Text object `c` (after `i`/`a`) around `p`.
fn text_object(v: &BufView, p: Pos, c: char, around: bool) -> Option<Region> {
    let lines = v.lines;
    match c {
        'w' | 'W' => word_object(lines, p, c == 'W', around),
        'p' => paragraph_object(lines, p.row, around),
        'm' => message_object(v, p.row, around),
        '"' | '\'' | '`' => quote_object(lines, p, c, around),
        '(' | ')' | 'b' => pair_object(lines, p, '(', ')', around),
        '[' | ']' => pair_object(lines, p, '[', ']', around),
        '{' | '}' | 'B' => pair_object(lines, p, '{', '}', around),
        '<' | '>' => pair_object(lines, p, '<', '>', around),
        _ => None,
    }
}

fn word_object(lines: &[String], p: Pos, big: bool, around: bool) -> Option<Region> {
    let chars = line_chars(lines, p.row);
    if chars.is_empty() {
        return None;
    }
    let col = p.col.min(chars.len() - 1);
    let run = |at: usize| -> (usize, usize) {
        let c = class(chars[at], big);
        let mut s = at;
        while s > 0 && class(chars[s - 1], big) == c {
            s -= 1;
        }
        let mut e = at;
        while e + 1 < chars.len() && class(chars[e + 1], big) == c {
            e += 1;
        }
        (s, e)
    };
    let (mut s, mut e) = run(col);
    if around {
        if class(chars[col], big) == 0 {
            // On blanks: blanks + the following word.
            if e + 1 < chars.len() {
                e = run(e + 1).1;
            }
        } else if e + 1 < chars.len() && class(chars[e + 1], big) == 0 {
            e = run(e + 1).1;
        } else if s > 0 && class(chars[s - 1], big) == 0 {
            s = run(s - 1).0;
        }
    }
    Some(Region::Chars { start: Pos::new(p.row, s), end: Pos::new(p.row, e) })
}

fn paragraph_object(lines: &[String], row: usize, around: bool) -> Option<Region> {
    let n = lines.len();
    if n == 0 {
        return None;
    }
    let blank = is_blank_row(lines, row);
    let mut s = row;
    while s > 0 && is_blank_row(lines, s - 1) == blank {
        s -= 1;
    }
    let mut e = row;
    while e + 1 < n && is_blank_row(lines, e + 1) == blank {
        e += 1;
    }
    if around {
        while e + 1 < n && is_blank_row(lines, e + 1) != blank {
            e += 1;
            if !blank {
                // `ap` on text: include the following blank lines only.
                if !is_blank_row(lines, e) {
                    e -= 1;
                    break;
                }
            }
        }
    }
    Some(Region::Lines { start: s, end: e })
}

/// `im`: the message's text rows; `am`: the whole message block.
/// A message block is `header, content…, divider, blank`.
fn message_object(v: &BufView, row: usize, around: bool) -> Option<Region> {
    let starts = v.message_starts;
    let i = starts.iter().rposition(|&s| s <= row)?;
    let start = starts[i];
    let next = starts.get(i + 1).copied().unwrap_or(v.lines.len());
    let end = next.checked_sub(1)?;
    if around {
        return Some(Region::Lines { start, end });
    }
    // Trim header and trailing divider/blank rows.
    let mut e = end;
    while e > start + 1 && is_blank_row(v.lines, e) {
        e -= 1;
    }
    if e <= start {
        return None;
    }
    Some(Region::Lines { start: start + 1, end: e })
}

fn quote_object(lines: &[String], p: Pos, q: char, around: bool) -> Option<Region> {
    let chars = line_chars(lines, p.row);
    let quotes: Vec<usize> = chars.iter().enumerate().filter(|(_, c)| **c == q).map(|(i, _)| i).collect();
    // Pair quotes from the start of the line, like vim.
    let (a, b) = quotes
        .chunks(2)
        .filter(|w| w.len() == 2)
        .map(|w| (w[0], w[1]))
        .find(|&(a, b)| p.col >= a && p.col <= b)
        .or_else(|| {
            // Cursor before the first pair on the line: use that pair.
            quotes.chunks(2).filter(|w| w.len() == 2).map(|w| (w[0], w[1])).find(|&(a, _)| a > p.col)
        })?;
    if around {
        Some(Region::Chars { start: Pos::new(p.row, a), end: Pos::new(p.row, b) })
    } else if b > a + 1 {
        Some(Region::Chars { start: Pos::new(p.row, a + 1), end: Pos::new(p.row, b - 1) })
    } else {
        None
    }
}

fn pair_object(lines: &[String], p: Pos, open: char, close: char, around: bool) -> Option<Region> {
    // Search backward for the unmatched opener (the cursor may sit on it).
    let mut depth = 0i32;
    let mut cur = Some(p);
    let mut open_pos = None;
    if ch_at(lines, p) == close {
        cur = step_back(lines, p);
    }
    while let Some(q) = cur {
        let c = ch_at(lines, q);
        if c == close {
            depth += 1;
        } else if c == open {
            if depth == 0 {
                open_pos = Some(q);
                break;
            }
            depth -= 1;
        }
        cur = step_back(lines, q);
    }
    let open_pos = open_pos?;
    // Forward for its closer.
    let mut depth = 0i32;
    let mut cur = step_fwd(lines, open_pos);
    let mut close_pos = None;
    while let Some(q) = cur {
        let c = ch_at(lines, q);
        if c == open {
            depth += 1;
        } else if c == close {
            if depth == 0 {
                close_pos = Some(q);
                break;
            }
            depth -= 1;
        }
        cur = step_fwd(lines, q);
    }
    let close_pos = close_pos?;
    if around {
        return Some(Region::Chars { start: open_pos, end: close_pos });
    }
    let s = step_fwd(lines, open_pos)?;
    let e = step_back(lines, close_pos)?;
    if s > e {
        return None;
    }
    // Skip a line-end position at either edge (`(\n…\n)` blocks).
    let s = if s.col >= line_len(lines, s.row) && s.row < e.row { Pos::new(s.row + 1, 0) } else { s };
    let e = if e.col >= line_len(lines, e.row) && e.row > s.row {
        Pos::new(e.row, last_col(lines, e.row))
    } else {
        e
    };
    Some(Region::Chars { start: s, end: clamp_inclusive(lines, e) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buf(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|s| s.to_string()).collect()
    }

    struct T {
        lines: Vec<String>,
        starts: Vec<usize>,
        nav: Nav,
        height: usize,
    }

    impl T {
        fn new(lines: &[&str]) -> Self {
            Self { lines: buf(lines), starts: vec![], nav: Nav::new(Pos::default(), 0), height: 10 }
        }
        fn at(mut self, row: usize, col: usize) -> Self {
            self.nav.cursor = Pos::new(row, col);
            self.nav.want_col = col;
            self
        }
        /// Feed keys written vim-style; `<C-x>` for ctrl, `<Esc>`, `<CR>`.
        fn keys(&mut self, s: &str) -> Vec<Outcome> {
            let mut outs = vec![];
            let mut chars = s.chars().peekable();
            while let Some(c) = chars.next() {
                let key = if c == '<' && chars.peek().is_some() {
                    let name: String = chars.by_ref().take_while(|&x| x != '>').collect();
                    match name.as_str() {
                        "Esc" => KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
                        "CR" => KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
                        n if n.starts_with("C-") => KeyEvent::new(
                            KeyCode::Char(n.chars().nth(2).unwrap()),
                            KeyModifiers::CONTROL,
                        ),
                        "lt" => KeyEvent::new(KeyCode::Char('<'), KeyModifiers::NONE),
                        other => panic!("unknown key {other}"),
                    }
                } else {
                    KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
                };
                let v = BufView { lines: &self.lines, height: self.height, message_starts: &self.starts };
                outs.push(self.nav.handle_key(key, &v));
            }
            outs
        }
        fn cur(&self) -> (usize, usize) {
            (self.nav.cursor.row, self.nav.cursor.col)
        }
        fn yanked(&mut self, keys: &str) -> String {
            match self.keys(keys).pop() {
                Some(Outcome::Yank { text, .. }) => text,
                other => panic!("expected yank, got {other:?}"),
            }
        }
    }

    #[test]
    fn hjkl_and_counts() {
        let mut t = T::new(&["hello world", "foo", "barbaz"]);
        t.keys("l");
        assert_eq!(t.cur(), (0, 1));
        t.keys("3l");
        assert_eq!(t.cur(), (0, 4));
        t.keys("j");
        assert_eq!(t.cur(), (1, 2), "clamped to short line");
        t.keys("j");
        assert_eq!(t.cur(), (2, 4), "want_col restored");
        t.keys("2k");
        assert_eq!(t.cur(), (0, 4));
        t.keys("100h");
        assert_eq!(t.cur(), (0, 0));
    }

    #[test]
    fn word_motions_cross_lines_and_stop_on_empty_lines() {
        let mut t = T::new(&["foo.bar baz", "", "  qux"]);
        t.keys("w");
        assert_eq!(t.cur(), (0, 3), "punctuation is its own word");
        t.keys("w");
        assert_eq!(t.cur(), (0, 4));
        t.keys("w");
        assert_eq!(t.cur(), (0, 8));
        t.keys("w");
        assert_eq!(t.cur(), (1, 0), "empty line is a word");
        t.keys("w");
        assert_eq!(t.cur(), (2, 2));
        t.keys("b");
        assert_eq!(t.cur(), (1, 0));
        t.keys("b");
        assert_eq!(t.cur(), (0, 8));
        let mut t = T::new(&["foo.bar baz"]);
        t.keys("W");
        assert_eq!(t.cur(), (0, 8), "WORD skips punctuation");
        t.keys("B");
        assert_eq!(t.cur(), (0, 0));
    }

    #[test]
    fn end_of_word_motions() {
        let mut t = T::new(&["one two", "three"]);
        t.keys("e");
        assert_eq!(t.cur(), (0, 2));
        t.keys("e");
        assert_eq!(t.cur(), (0, 6));
        t.keys("e");
        assert_eq!(t.cur(), (1, 4));
        t.keys("ge");
        assert_eq!(t.cur(), (0, 6));
    }

    #[test]
    fn line_motions() {
        let mut t = T::new(&["   indented line  "]).at(0, 8);
        t.keys("0");
        assert_eq!(t.cur(), (0, 0));
        t.keys("^");
        assert_eq!(t.cur(), (0, 3));
        t.keys("$");
        assert_eq!(t.cur(), (0, 17));
        t.keys("g_");
        assert_eq!(t.cur(), (0, 15));
    }

    #[test]
    fn gg_g_and_counted_goto() {
        let mut t = T::new(&["a", "  b", "c", "d"]).at(2, 0);
        t.keys("gg");
        assert_eq!(t.cur(), (0, 0));
        t.keys("G");
        assert_eq!(t.cur(), (3, 0));
        t.keys("2G");
        assert_eq!(t.cur(), (1, 2), "goes to first non-blank");
        t.keys("3gg");
        assert_eq!(t.cur(), (2, 0));
    }

    #[test]
    fn find_and_repeat() {
        let mut t = T::new(&["a,b,c,d"]);
        t.keys("f,");
        assert_eq!(t.cur(), (0, 1));
        t.keys(";");
        assert_eq!(t.cur(), (0, 3));
        t.keys(",");
        assert_eq!(t.cur(), (0, 1));
        t.keys("$F,");
        assert_eq!(t.cur(), (0, 5));
        t.keys("0t,");
        assert_eq!(t.cur(), (0, 0), "t, from 'a' stays before ','");
        t.keys("l;");
        assert_eq!(t.cur(), (0, 2), "; after t does not get stuck");
    }

    #[test]
    fn paragraphs() {
        let mut t = T::new(&["a", "b", "", "c", "", "", "d"]);
        t.keys("}");
        assert_eq!(t.cur(), (2, 0));
        t.keys("}");
        assert_eq!(t.cur(), (4, 0));
        t.keys("}");
        assert_eq!(t.cur(), (6, 0));
        t.keys("{");
        assert_eq!(t.cur(), (5, 0));
    }

    #[test]
    fn charwise_visual_yank_is_inclusive() {
        let mut t = T::new(&["hello world"]);
        assert_eq!(t.yanked("vey"), "hello");
        assert_eq!(t.nav.visual, None);
        assert_eq!(t.cur(), (0, 0), "cursor returns to start");
        let mut t = T::new(&["hello world"]).at(0, 6);
        assert_eq!(t.yanked("v$y"), "world");
    }

    #[test]
    fn multiline_visual_and_swap() {
        let mut t = T::new(&["abc", "def", "ghi"]).at(0, 1);
        t.keys("vjo");
        assert_eq!(t.cur(), (0, 1));
        assert_eq!(t.nav.anchor, Some(Pos::new(1, 1)));
        assert_eq!(t.yanked("y"), "bc\nde");
    }

    #[test]
    fn linewise_and_block_visual() {
        let mut t = T::new(&["abc", "def", "ghi"]).at(0, 1);
        assert_eq!(t.yanked("Vjy"), "abc\ndef");
        let mut t = T::new(&["abcd", "efgh", "ijkl"]).at(0, 1);
        assert_eq!(t.yanked("<C-v>jjly"), "bc\nfg\njk");
    }

    #[test]
    fn switching_and_toggling_visual_kinds() {
        let mut t = T::new(&["abc"]);
        t.keys("v");
        assert_eq!(t.nav.mode_label(), "VISUAL");
        t.keys("V");
        assert_eq!(t.nav.mode_label(), "V-LINE");
        t.keys("V");
        assert_eq!(t.nav.mode_label(), "CHAT");
        t.keys("v<Esc>");
        assert_eq!(t.nav.visual, None);
        assert_eq!(t.keys("<Esc>"), vec![Outcome::Exit]);
    }

    #[test]
    fn gv_reselects_last_selection() {
        let mut t = T::new(&["hello world"]);
        t.keys("vll<Esc>0");
        t.keys("gv");
        assert_eq!(t.nav.visual, Some(VisualKind::Char));
        assert_eq!(t.yanked("y"), "hel");
    }

    #[test]
    fn operator_yank_with_motions() {
        let mut t = T::new(&["foo bar baz", "next"]);
        assert_eq!(t.yanked("yw"), "foo ");
        assert_eq!(t.yanked("2yw"), "foo bar ");
        assert_eq!(t.yanked("ye"), "foo");
        assert_eq!(t.yanked("y$"), "foo bar baz");
        assert_eq!(t.yanked("yy"), "foo bar baz");
        assert_eq!(t.yanked("2yy"), "foo bar baz\nnext");
        assert_eq!(t.yanked("yj"), "foo bar baz\nnext");
        assert_eq!(t.yanked("Y"), "foo bar baz");
        let mut t = T::new(&["foo bar"]).at(0, 4);
        assert_eq!(t.yanked("yw"), "bar", "yw on last word stops at line end");
        assert_eq!(t.yanked("yb"), "foo ");
    }

    #[test]
    fn text_objects() {
        let mut t = T::new(&["call(foo, \"a b\") [x]"]).at(0, 6);
        assert_eq!(t.yanked("yiw"), "foo");
        // `aw` on "foo" (followed by ",") has no trailing blank: takes the leading one? No —
        // there is none either, so it is just the word.
        assert_eq!(t.yanked("yaw"), "foo");
        let mut t = T::new(&["call(foo, \"a b\") [x]"]).at(0, 12);
        assert_eq!(t.yanked("yi\""), "a b");
        assert_eq!(t.yanked("ya\""), "\"a b\"");
        let mut t = T::new(&["call(foo, \"a b\") [x]"]).at(0, 7);
        assert_eq!(t.yanked("yi("), "foo, \"a b\"");
        assert_eq!(t.yanked("yab"), "(foo, \"a b\")");
        let mut t = T::new(&["call(foo, \"a b\") [x]"]).at(0, 18);
        assert_eq!(t.yanked("yi["), "x");
    }

    #[test]
    fn multiline_bracket_object() {
        let mut t = T::new(&["fn x() {", "  body", "}"]).at(1, 3);
        assert_eq!(t.yanked("yi{"), "  body");
        assert_eq!(t.yanked("ya{"), "{\n  body\n}");
    }

    #[test]
    fn visual_text_object_selects() {
        let mut t = T::new(&["alpha beta gamma"]).at(0, 7);
        t.keys("viw");
        assert_eq!(t.nav.anchor, Some(Pos::new(0, 6)));
        assert_eq!(t.cur(), (0, 9));
        assert_eq!(t.yanked("y"), "beta");
    }

    #[test]
    fn paragraph_and_message_objects() {
        let mut t = T::new(&["a", "b", "", "c"]);
        assert_eq!(t.yanked("yip"), "a\nb");
        assert_eq!(t.yanked("yap"), "a\nb\n");
        // header, 2 content rows, divider "", blank ""
        let mut t = T::new(&["@ ", "hello", "world", "", "", "@ ", "next", "", ""]).at(2, 0);
        t.starts = vec![0, 5];
        assert_eq!(t.yanked("yim"), "hello\nworld");
        t.keys("]]");
        assert_eq!(t.cur(), (5, 0));
        t.keys("[[");
        assert_eq!(t.cur(), (0, 0));
        t.keys("j");
        assert_eq!(t.yanked("vamy"), "@ \nhello\nworld\n\n");
    }

    #[test]
    fn view_commands_keep_cursor_visible() {
        let lines: Vec<String> = (0..100).map(|i| format!("line {i}")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let mut t = T::new(&refs);
        t.height = 10;
        t.keys("<C-d>");
        assert_eq!(t.cur().0, 5);
        t.keys("<C-f>");
        assert_eq!(t.cur().0, 13);
        assert!(t.nav.view_top <= 13 && 13 < t.nav.view_top + 10);
        t.keys("50Gzz"); // row 49
        assert_eq!(t.nav.view_top, 44);
        t.keys("zt");
        assert_eq!(t.nav.view_top, 47, "zt keeps scrolloff rows above");
        t.keys("zb");
        assert_eq!(t.nav.view_top, 42);
        t.keys("H");
        assert_eq!(t.cur().0, 44, "H honours scrolloff");
        assert_eq!(t.nav.view_top, 42, "H does not scroll");
        t.keys("L");
        assert_eq!(t.cur().0, 49);
        assert_eq!(t.nav.view_top, 42, "L does not scroll");
        t.keys("G");
        assert_eq!(t.nav.view_top, 90);
        t.keys("<C-y><C-y><C-y><C-y><C-y><C-y><C-y><C-y><C-y><C-y>");
        assert!(t.cur().0 < 90, "cursor dragged into view");
    }

    #[test]
    fn outcomes_for_app_keys() {
        let mut t = T::new(&["hello world"]);
        assert_eq!(t.keys("/"), vec![Outcome::Search]);
        assert_eq!(t.keys("n"), vec![Outcome::NextMatch]);
        assert_eq!(t.keys("N"), vec![Outcome::PrevMatch]);
        assert_eq!(t.keys("*"), vec![Outcome::SearchWord("hello".into())]);
        assert_eq!(t.keys("p"), vec![Outcome::Put]);
        assert_eq!(t.keys("i"), vec![Outcome::Insert]);
        assert_eq!(t.keys(":"), vec![Outcome::Command]);
        assert_eq!(t.keys("q"), vec![Outcome::Exit]);
        assert_eq!(t.keys("v<CR>").pop(), Some(Outcome::ActionMenu));
    }

    #[test]
    fn register_prefix_and_pending_escape() {
        let mut t = T::new(&["hello world"]);
        assert_eq!(t.yanked("\"+yiw"), "hello");
        t.keys("y");
        assert_eq!(t.nav.showcmd, "y");
        assert_eq!(t.keys("<Esc>"), vec![Outcome::Handled], "Esc cancels pending op first");
        assert!(t.nav.showcmd.is_empty());
    }

    #[test]
    fn empty_buffer_is_safe() {
        let mut t = T::new(&[]);
        t.keys("jjkkwbeG$0ggyyvy<C-d><C-v>yiwzz");
        assert_eq!(t.cur(), (0, 0));
    }

    #[test]
    fn region_cols_for_rendering() {
        let r = Region::Chars { start: Pos::new(0, 2), end: Pos::new(1, 1) };
        assert_eq!(r.cols_on_row(0, 5), Some((2, 5)));
        assert_eq!(r.cols_on_row(1, 5), Some((0, 2)));
        assert_eq!(r.cols_on_row(2, 5), None);
        let r = Region::Lines { start: 0, end: 0 };
        assert_eq!(r.cols_on_row(0, 0), Some((0, 1)), "empty selected line shows one cell");
    }
}
