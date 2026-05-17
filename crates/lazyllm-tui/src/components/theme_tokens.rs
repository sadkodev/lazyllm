use ratatui::style::Color;

// ── Background ───────────────────────────────────────────────────────────
pub const BG_BASE: Color = Color::Black;
pub const BG_EMULATOR: Color = Color::Rgb(2, 4, 8);
pub const BG_SELECTION: Color = Color::Rgb(30, 40, 70);
pub const BG_CURSOR: Color = Color::Rgb(40, 55, 90);
pub const BG_HIGHLIGHT: Color = Color::Rgb(25, 35, 65);
pub const BG_CODE: Color = Color::Black;
pub const BG_INLINE_CODE: Color = Color::Rgb(30, 35, 50);

// ── Foreground ───────────────────────────────────────────────────────────
pub const FG_DEFAULT: Color = Color::White;
pub const FG_DIM: Color = Color::DarkGray;
pub const FG_LINE_NUM: Color = Color::DarkGray;
pub const FG_LINE_NUM_ACTIVE: Color = Color::White;
pub const FG_DIVIDER: Color = Color::DarkGray;
pub const FG_INLINE_CODE: Color = Color::Rgb(200, 180, 255);
pub const FG_BLOCKQUOTE: Color = Color::DarkGray;
pub const FG_TABLE_HEADER: Color = Color::Cyan;
pub const FG_TABLE_CELL: Color = Color::White;

// ── Semantic ─────────────────────────────────────────────────────────────
pub const FG_USER: Color = Color::Cyan;
pub const FG_AI: Color = Color::Green;
pub const FG_SYSTEM: Color = Color::Yellow;
pub const FG_BOLD: Color = Color::Yellow;
pub const FG_SEARCH_HIT: Color = Color::Yellow;

// ── Code block borders ──────────────────────────────────────────────────
pub const BORDER_CODE: Color = Color::DarkGray;
pub const BORDER_TERMINAL: Color = Color::DarkGray;
pub const BORDER_TOOL: Color = Color::Yellow;
pub const BORDER_THINKING: Color = Color::DarkGray;

// ── Diff ─────────────────────────────────────────────────────────────────
pub const DIFF_ADDED: Color = Color::Green;
pub const DIFF_REMOVED: Color = Color::Red;
pub const DIFF_HUNK: Color = Color::Cyan;
pub const DIFF_META: Color = Color::Magenta;
pub const DIFF_DEFAULT: Color = Color::White;

// ── Terminal ─────────────────────────────────────────────────────────────
pub const FG_TERMINAL: Color = Color::LightGreen;

// ── Thinking ──────────────────────────────────────────────────────────────
pub const FG_THINKING: Color = Color::DarkGray;
pub const BG_THINKING: Color = Color::Black;

// ── Headings ─────────────────────────────────────────────────────────────
pub const FG_H1: Color = Color::Magenta;
pub const FG_H2: Color = Color::Blue;

// ── Blockquote ───────────────────────────────────────────────────────────
pub const BORDER_BLOCKQUOTE: Color = Color::Rgb(80, 90, 110);

// ── Popup / overlay ──────────────────────────────────────────────────────
pub const BORDER_POPUP: Color = Color::Rgb(60, 75, 95);

// ── Backward-compatible aliases ──────────────────────────────────────────
pub const EMULATOR_BG: Color = BG_EMULATOR;
pub const SELECTION_BG: Color = BG_SELECTION;
pub const BORDER_COLOR: Color = Color::Rgb(40, 40, 40);
pub const POPUP_BORDER: Color = BORDER_POPUP;
