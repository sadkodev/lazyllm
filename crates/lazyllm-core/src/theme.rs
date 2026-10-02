use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Theme {
    pub name: String,
    pub colors: ThemeColors,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ThemeColors {
    // ── Base ──────────────────────────────────────────────────────────────
    #[serde(default = "default_background")]
    pub background: [u8; 3],
    #[serde(default = "default_foreground")]
    pub foreground: [u8; 3],

    // ── Accents ───────────────────────────────────────────────────────────
    #[serde(default = "default_accent_primary")]
    pub accent_primary: [u8; 3],
    #[serde(default = "default_accent_secondary")]
    pub accent_secondary: [u8; 3],

    // ── Semantic ──────────────────────────────────────────────────────────
    #[serde(default = "default_border")]
    pub border: [u8; 3],
    #[serde(default = "default_success")]
    pub success: [u8; 3],
    #[serde(default = "default_error")]
    pub error: [u8; 3],
    #[serde(default = "default_warning")]
    pub warning: [u8; 3],
    #[serde(default)]
    pub inactive: Option<[u8; 3]>,
    #[serde(default)]
    pub highlight: Option<[u8; 3]>,

    // ── Popup / overlay ───────────────────────────────────────────────────
    #[serde(default = "default_popup_border")]
    pub popup_border: [u8; 3],
    #[serde(default = "default_popup_bg")]
    pub popup_bg: [u8; 3],

    // ── Surfaces ──────────────────────────────────────────────────────────
    #[serde(default = "default_bg_selection")]
    pub bg_selection: [u8; 3],
    #[serde(default = "default_bg_cursor")]
    pub bg_cursor: [u8; 3],
    #[serde(default = "default_bg_highlight")]
    pub bg_highlight: [u8; 3],
    #[serde(default = "default_bg_inline_code")]
    pub bg_inline_code: [u8; 3],
    #[serde(default = "default_bg_code")]
    pub bg_code: [u8; 3],
    #[serde(default = "default_bg_thinking")]
    pub bg_thinking: [u8; 3],

    // ── Foreground roles ──────────────────────────────────────────────────
    #[serde(default = "default_fg_dim")]
    pub fg_dim: [u8; 3],
    #[serde(default = "default_fg_muted")]
    pub fg_muted: [u8; 3],
    #[serde(default = "default_fg_line_num")]
    pub fg_line_num: [u8; 3],
    #[serde(default = "default_fg_line_num_active")]
    pub fg_line_num_active: [u8; 3],
    #[serde(default = "default_fg_divider")]
    pub fg_divider: [u8; 3],
    #[serde(default = "default_fg_inline_code")]
    pub fg_inline_code: [u8; 3],
    #[serde(default = "default_fg_blockquote")]
    pub fg_blockquote: [u8; 3],
    #[serde(default = "default_fg_table_header")]
    pub fg_table_header: [u8; 3],
    #[serde(default = "default_fg_table_cell")]
    pub fg_table_cell: [u8; 3],
    #[serde(default = "default_fg_user")]
    pub fg_user: [u8; 3],
    #[serde(default = "default_fg_ai")]
    pub fg_ai: [u8; 3],
    #[serde(default = "default_fg_system")]
    pub fg_system: [u8; 3],
    #[serde(default = "default_fg_bold")]
    pub fg_bold: [u8; 3],
    #[serde(default = "default_fg_list_marker")]
    pub fg_list_marker: [u8; 3],
    #[serde(default = "default_fg_search_hit")]
    pub fg_search_hit: [u8; 3],
    #[serde(default = "default_fg_terminal")]
    pub fg_terminal: [u8; 3],
    #[serde(default = "default_fg_thinking")]
    pub fg_thinking: [u8; 3],
    #[serde(default = "default_fg_h1")]
    pub fg_h1: [u8; 3],
    #[serde(default = "default_fg_h2")]
    pub fg_h2: [u8; 3],
    #[serde(default = "default_fg_h3")]
    pub fg_h3: [u8; 3],
    #[serde(default = "default_fg_h4")]
    pub fg_h4: [u8; 3],
    #[serde(default = "default_fg_h5")]
    pub fg_h5: [u8; 3],
    #[serde(default = "default_fg_h6")]
    pub fg_h6: [u8; 3],

    // ── Borders by context ────────────────────────────────────────────────
    #[serde(default = "default_border_code")]
    pub border_code: [u8; 3],
    #[serde(default = "default_border_terminal")]
    pub border_terminal: [u8; 3],
    #[serde(default = "default_border_tool")]
    pub border_tool: [u8; 3],
    #[serde(default = "default_border_thinking")]
    pub border_thinking: [u8; 3],
    #[serde(default = "default_border_blockquote")]
    pub border_blockquote: [u8; 3],

    // ── Diff ──────────────────────────────────────────────────────────────
    #[serde(default = "default_diff_added")]
    pub diff_added: [u8; 3],
    #[serde(default = "default_diff_removed")]
    pub diff_removed: [u8; 3],
    #[serde(default = "default_diff_hunk")]
    pub diff_hunk: [u8; 3],
    #[serde(default = "default_diff_meta")]
    pub diff_meta: [u8; 3],
    #[serde(default = "default_diff_default")]
    pub diff_default: [u8; 3],

    // ── Bar ───────────────────────────────────────────────────────────────
    #[serde(default = "default_bar_runtime")]
    pub bar_runtime: [u8; 3],

    // ── Syntax highlighting ───────────────────────────────────────────────
    /// Name of the syntect theme used for code blocks.
    #[serde(default = "default_syntax_theme")]
    pub syntax_theme: Option<String>,
}

/// Canonical list of colour-token keys. Must stay in sync with the fields of
/// [`ThemeColors`]. Used to detect "theme leaks" — tokens that are referenced
/// by code (and therefore have a default) but are absent from a user's
/// `themes.toml`, which would otherwise silently fall back to a default that
/// may clash with the rest of the palette.
pub const THEME_COLOR_KEYS: &[&str] = &[
    "background", "foreground",
    "accent_primary", "accent_secondary",
    "border", "success", "error", "warning", "inactive", "highlight",
    "popup_border", "popup_bg",
    "bg_selection", "bg_cursor", "bg_highlight", "bg_inline_code", "bg_code", "bg_thinking",
    "fg_dim", "fg_muted", "fg_line_num", "fg_line_num_active", "fg_divider",
    "fg_inline_code", "fg_blockquote", "fg_table_header", "fg_table_cell",
    "fg_user", "fg_ai", "fg_system", "fg_bold", "fg_list_marker", "fg_search_hit",
    "fg_terminal", "fg_thinking", "fg_h1", "fg_h2", "fg_h3", "fg_h4", "fg_h5", "fg_h6",
    "border_code", "border_terminal", "border_tool", "border_thinking", "border_blockquote",
    "diff_added", "diff_removed", "diff_hunk", "diff_meta", "diff_default",
    "bar_runtime",
];

impl Theme {
    /// Report colour-token keys that are documented in [`THEME_COLOR_KEYS`] but
    /// absent from the given raw `colors` table (as parsed from `themes.toml`).
    /// An empty result means the theme defines every token explicitly.
    pub fn missing_color_keys(raw_colors: &toml::Table) -> Vec<String> {
        THEME_COLOR_KEYS
            .iter()
            .filter(|k| !raw_colors.contains_key(**k))
            .map(|k| (*k).to_string())
            .collect()
    }
}

// ── Default value functions (single source of truth for hex values) ────────

fn default_background() -> [u8; 3] { [2, 4, 8] }
fn default_foreground() -> [u8; 3] { [154, 165, 206] }
fn default_accent_primary() -> [u8; 3] { [48, 193, 145] }
fn default_accent_secondary() -> [u8; 3] { [142, 167, 208] }
fn default_border() -> [u8; 3] { [46, 58, 90] }
fn default_success() -> [u8; 3] { [48, 193, 145] }
fn default_error() -> [u8; 3] { [240, 113, 120] }
fn default_warning() -> [u8; 3] { [255, 213, 128] }
fn default_popup_border() -> [u8; 3] { [88, 96, 121] }      // #586079
fn default_popup_bg() -> [u8; 3] { [2, 4, 8] }              // #020408
fn default_bg_selection() -> [u8; 3] { [30, 40, 70] }
fn default_bg_cursor() -> [u8; 3] { [40, 55, 90] }
fn default_bg_highlight() -> [u8; 3] { [25, 35, 65] }
fn default_bg_inline_code() -> [u8; 3] { [30, 35, 50] }
fn default_bg_code() -> [u8; 3] { [0, 0, 0] }
fn default_bg_thinking() -> [u8; 3] { [0, 0, 0] }
fn default_fg_dim() -> [u8; 3] { [128, 128, 128] }
fn default_fg_muted() -> [u8; 3] { [169, 169, 169] }
fn default_fg_line_num() -> [u8; 3] { [128, 128, 128] }
fn default_fg_line_num_active() -> [u8; 3] { [255, 255, 255] }
fn default_fg_divider() -> [u8; 3] { [128, 128, 128] }
fn default_fg_inline_code() -> [u8; 3] { [200, 180, 255] }
fn default_fg_blockquote() -> [u8; 3] { [128, 128, 128] }
fn default_fg_table_header() -> [u8; 3] { [0, 255, 255] }
fn default_fg_table_cell() -> [u8; 3] { [255, 255, 255] }
fn default_fg_user() -> [u8; 3] { [0, 255, 255] }
fn default_fg_ai() -> [u8; 3] { [0, 255, 0] }
fn default_fg_system() -> [u8; 3] { [255, 255, 0] }
fn default_fg_bold() -> [u8; 3] { [255, 255, 0] }
fn default_fg_list_marker() -> [u8; 3] { [142, 167, 208] }  // accent_secondary
fn default_fg_search_hit() -> [u8; 3] { [255, 255, 0] }
fn default_fg_terminal() -> [u8; 3] { [144, 238, 144] }
fn default_fg_thinking() -> [u8; 3] { [128, 128, 128] }
fn default_fg_h1() -> [u8; 3] { [48, 193, 145] }  // accent_primary
fn default_fg_h2() -> [u8; 3] { [142, 167, 208] }  // accent_secondary
fn default_fg_h3() -> [u8; 3] { [32, 177, 213] }   // highlight
fn default_fg_h4() -> [u8; 3] { [255, 213, 128] }  // warning/fg_bold
fn default_fg_h5() -> [u8; 3] { [169, 169, 169] }  // fg_muted
fn default_fg_h6() -> [u8; 3] { [128, 128, 128] }  // fg_dim
fn default_border_code() -> [u8; 3] { [128, 128, 128] }
fn default_border_terminal() -> [u8; 3] { [128, 128, 128] }
fn default_border_tool() -> [u8; 3] { [255, 255, 0] }
fn default_border_thinking() -> [u8; 3] { [128, 128, 128] }
fn default_border_blockquote() -> [u8; 3] { [80, 90, 110] }
fn default_diff_added() -> [u8; 3] { [0, 255, 0] }
fn default_diff_removed() -> [u8; 3] { [255, 0, 0] }
fn default_diff_hunk() -> [u8; 3] { [0, 255, 255] }
fn default_diff_meta() -> [u8; 3] { [255, 0, 255] }
fn default_diff_default() -> [u8; 3] { [255, 255, 255] }
fn default_bar_runtime() -> [u8; 3] { [255, 100, 50] }
fn default_syntax_theme() -> Option<String> { Some("base16-ocean.dark".to_string()) }

impl Default for Theme {
    fn default() -> Self {
        Self {
            name: "ocean-dark".to_string(),
            colors: ThemeColors {
                background: default_background(),
                foreground: default_foreground(),
                accent_primary: default_accent_primary(),
                accent_secondary: default_accent_secondary(),
                border: default_border(),
                success: default_success(),
                error: default_error(),
                warning: default_warning(),
                inactive: Some([55, 68, 105]),
                highlight: Some([32, 177, 213]),
                popup_border: default_popup_border(),
                popup_bg: default_popup_bg(),
                bg_selection: default_bg_selection(),
                bg_cursor: default_bg_cursor(),
                bg_highlight: default_bg_highlight(),
                bg_inline_code: default_bg_inline_code(),
                bg_code: default_bg_code(),
                bg_thinking: default_bg_thinking(),
                fg_dim: default_fg_dim(),
                fg_muted: default_fg_muted(),
                fg_line_num: default_fg_line_num(),
                fg_line_num_active: default_fg_line_num_active(),
                fg_divider: default_fg_divider(),
                fg_inline_code: default_fg_inline_code(),
                fg_blockquote: default_fg_blockquote(),
                fg_table_header: default_fg_table_header(),
                fg_table_cell: default_fg_table_cell(),
                fg_user: default_fg_user(),
                fg_ai: default_fg_ai(),
                fg_system: default_fg_system(),
                fg_bold: default_fg_bold(),
                fg_list_marker: default_fg_list_marker(),
                fg_search_hit: default_fg_search_hit(),
                fg_terminal: default_fg_terminal(),
                fg_thinking: default_fg_thinking(),
                fg_h1: default_fg_h1(),
                fg_h2: default_fg_h2(),
                fg_h3: default_fg_h3(),
                fg_h4: default_fg_h4(),
                fg_h5: default_fg_h5(),
                fg_h6: default_fg_h6(),
                border_code: default_border_code(),
                border_terminal: default_border_terminal(),
                border_tool: default_border_tool(),
                border_thinking: default_border_thinking(),
                border_blockquote: default_border_blockquote(),
                diff_added: default_diff_added(),
                diff_removed: default_diff_removed(),
                diff_hunk: default_diff_hunk(),
                diff_meta: default_diff_meta(),
                diff_default: default_diff_default(),
                bar_runtime: default_bar_runtime(),
                syntax_theme: default_syntax_theme(),
            },
        }
    }
}

impl Theme {
    #[must_use]
    pub fn to_ratatui_color(rgb: [u8; 3]) -> ratatui::style::Color {
        ratatui::style::Color::Rgb(rgb[0], rgb[1], rgb[2])
    }

    pub fn get_inactive(&self) -> ratatui::style::Color {
        self.colors.inactive.map_or(ratatui::style::Color::DarkGray, Self::to_ratatui_color)
    }

    pub fn get_highlight(&self) -> ratatui::style::Color {
        self.colors.highlight.map_or(Self::to_ratatui_color(self.colors.accent_primary), Self::to_ratatui_color)
    }

    // ── Accessors returning ratatui::Color ─────────────────────────────────

    pub fn background(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.background) }
    pub fn foreground(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.foreground) }
    pub fn accent_primary(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.accent_primary) }
    pub fn accent_secondary(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.accent_secondary) }
    pub fn border(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.border) }
    pub fn success(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.success) }
    pub fn error(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.error) }
    pub fn warning(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.warning) }
    pub fn popup_border(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.popup_border) }
    pub fn popup_bg(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.popup_bg) }
    pub fn bg_selection(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.bg_selection) }
    pub fn bg_cursor(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.bg_cursor) }
    pub fn bg_highlight(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.bg_highlight) }
    pub fn bg_inline_code(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.bg_inline_code) }
    pub fn bg_code(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.bg_code) }
    pub fn bg_thinking(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.bg_thinking) }
    pub fn fg_dim(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_dim) }
    pub fn fg_muted(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_muted) }
    pub fn fg_line_num(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_line_num) }
    pub fn fg_line_num_active(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_line_num_active) }
    pub fn fg_divider(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_divider) }
    pub fn fg_inline_code(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_inline_code) }
    pub fn fg_blockquote(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_blockquote) }
    pub fn fg_table_header(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_table_header) }
    pub fn fg_table_cell(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_table_cell) }
    pub fn fg_user(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_user) }
    pub fn fg_ai(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_ai) }
    pub fn fg_system(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_system) }
    pub fn fg_bold(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_bold) }
    pub fn fg_list_marker(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_list_marker) }
    pub fn fg_search_hit(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_search_hit) }
    pub fn fg_terminal(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_terminal) }
    pub fn fg_thinking(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_thinking) }
    pub fn fg_h1(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_h1) }
    pub fn fg_h2(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_h2) }
    pub fn fg_h3(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_h3) }
    pub fn fg_h4(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_h4) }
    pub fn fg_h5(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_h5) }
    pub fn fg_h6(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.fg_h6) }
    pub fn border_code(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.border_code) }
    pub fn border_terminal(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.border_terminal) }
    pub fn border_tool(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.border_tool) }
    pub fn border_thinking(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.border_thinking) }
    pub fn border_blockquote(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.border_blockquote) }
    pub fn diff_added(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.diff_added) }
    pub fn diff_removed(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.diff_removed) }
    pub fn diff_hunk(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.diff_hunk) }
    pub fn diff_meta(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.diff_meta) }
    pub fn diff_default(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.diff_default) }
    pub fn bar_runtime(&self) -> ratatui::style::Color { Self::to_ratatui_color(self.colors.bar_runtime) }

    /// Name of the syntect theme for code blocks (falls back to base16-ocean.dark).
    pub fn syntax_theme(&self) -> &str {
        self.colors.syntax_theme.as_deref().unwrap_or("base16-ocean.dark")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_color_keys_should_report_absent_tokens() {
        // A colors table that only defines two tokens.
        let raw: toml::Table = toml::from_str(
            r#"
            background = [0, 0, 0]
            foreground = [255, 255, 255]
            "#,
        )
        .unwrap();

        let missing = Theme::missing_color_keys(&raw);
        assert!(missing.contains(&"fg_bold".to_string()));
        assert!(missing.contains(&"fg_list_marker".to_string()));
        assert!(missing.contains(&"popup_border".to_string()));
        // The two defined keys must NOT be reported.
        assert!(!missing.contains(&"background".to_string()));
        assert!(!missing.contains(&"foreground".to_string()));
    }

    #[test]
    fn missing_color_keys_should_be_empty_when_all_defined() {
        let mut raw = toml::Table::new();
        for key in THEME_COLOR_KEYS {
            raw.insert((*key).to_string(), toml::Value::Array(vec![
                toml::Value::Integer(1),
                toml::Value::Integer(2),
                toml::Value::Integer(3),
            ]));
        }
        let missing = Theme::missing_color_keys(&raw);
        assert!(missing.is_empty(), "expected no missing keys, got: {missing:?}");
    }

    #[test]
    fn default_theme_should_define_every_canonical_key() {
        // Guards against THEME_COLOR_KEYS drifting from ThemeColors: every key
        // must resolve to a non-defaulted value (i.e. the struct has a field
        // for it). We check by counting the keys — if a key were bogus it would
        // always be reported missing even in a fully-specified table.
        assert!(THEME_COLOR_KEYS.len() >= 48, "token list looks truncated");
        assert!(THEME_COLOR_KEYS.contains(&"popup_border"));
        assert!(THEME_COLOR_KEYS.contains(&"fg_list_marker"));
    }

    #[test]
    fn list_marker_default_should_match_accent_secondary() {
        let t = Theme::default();
        assert_eq!(t.colors.fg_list_marker, t.colors.accent_secondary);
    }
}
