//! Nerd Font glyphs used by windows. Colours never live here: callers style
//! them with the theme (`LineStyle`), so every theme applies.
//!
//! Glyphs are written as `\u{…}` escapes: private-use characters are
//! invisible in most editors and easily lost in copy/paste.

use std::path::Path;

pub const FOLD_CLOSED: &str = "\u{f105}"; // nf-fa-angle_right
pub const FOLD_OPEN: &str = "\u{f107}"; // nf-fa-angle_down

pub const OK: &str = "\u{f012c}"; // nf-md-check
pub const FAIL: &str = "\u{f015a}"; // nf-md-close_circle

pub const FILE_ADDED: &str = "\u{f457}"; // nf-oct-diff_added
pub const FILE_MODIFIED: &str = "\u{f459}"; // nf-oct-diff_modified
pub const FILE_DELETED: &str = "\u{f458}"; // nf-oct-diff_removed

pub const EDIT: &str = "\u{f03eb}"; // nf-md-pencil
pub const SUBAGENT: &str = "\u{f06a9}"; // nf-md-robot
pub const CLOCK: &str = "\u{f0954}"; // nf-md-clock_outline
pub const HUNK: &str = "\u{f0624}"; // nf-md-code_tags
pub const CHANGES: &str = "\u{f0993}"; // nf-md-file_compare

/// Glyph of a tool, by name (`subN:` prefixes of sub-agent calls ignored).
#[allow(clippy::match_same_arms)]
pub fn tool(name: &str) -> &'static str {
    let base = name.rsplit(':').next().unwrap_or(name);
    match base {
        "read_file" | "nvim_read_file" => "\u{f021e}", // nf-md-file_eye
        "write_file" => EDIT,
        "replace_in_file" | "nvim_replace_lines" | "nvim_insert" => "\u{f06d4}", // nf-md-file_replace
        "shell_command" | "nvim_exec_command" => "\u{f489}", // nf-oct-terminal
        "delegate" => SUBAGENT,
        "grep" | "search" | "find" => "\u{f002}", // nf-fa-search
        "tree" | "list_dir" | "ls" => "\u{f0645}", // nf-md-file_tree
        "web_fetch" | "fetch" => "\u{f059f}", // nf-md-web
        _ => "\u{f0493}", // nf-md-cog
    }
}

/// Glyph of a file, by name / extension.
#[allow(clippy::match_same_arms)]
pub fn file(path: &Path) -> &'static str {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    match name {
        "Cargo.toml" | "Cargo.lock" => return "\u{e7a8}", // nf-dev-rust
        "Dockerfile" => return "\u{f308}",                 // nf-linux-docker
        "Makefile" => return "\u{e615}",                   // nf-seti-config
        "README.md" => return "\u{f00ba}",                 // nf-md-book_open
        ".gitignore" => return "\u{e702}",                 // nf-dev-git
        _ => {}
    }
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "rs" => "\u{e7a8}",
        "py" => "\u{e73c}",
        "js" | "mjs" | "cjs" => "\u{e74e}",
        "ts" | "tsx" => "\u{e628}",
        "jsx" => "\u{e7ba}",
        "go" => "\u{e627}",
        "c" | "h" => "\u{e61e}",
        "cpp" | "cc" | "hpp" => "\u{e61d}",
        "java" => "\u{e738}",
        "lua" => "\u{e620}",
        "rb" => "\u{e739}",
        "php" => "\u{e73d}",
        "sh" | "bash" | "zsh" | "fish" => "\u{f489}",
        "md" => "\u{e73e}",
        "toml" => "\u{e6b2}",
        "json" => "\u{e60b}",
        "yaml" | "yml" => "\u{e6a8}",
        "html" => "\u{e736}",
        "css" | "scss" => "\u{e749}",
        "sql" => "\u{e706}",
        "lock" => "\u{f023}",
        "txt" | "log" => "\u{f0219}", // nf-md-file_document
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" => "\u{f1c5}",
        _ => "\u{f15b}", // nf-fa-file
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_glyph_is_present() {
        for g in [FOLD_CLOSED, FOLD_OPEN, OK, FAIL, FILE_ADDED, FILE_MODIFIED, FILE_DELETED, EDIT, SUBAGENT, CLOCK, HUNK, CHANGES] {
            assert_eq!(g.chars().count(), 1, "{g:?}");
        }
        for f in ["a.rs", "a.py", "Cargo.toml", "noext", "x.weird"] {
            assert_eq!(file(Path::new(f)).chars().count(), 1, "{f}");
        }
        assert_eq!(file(Path::new("src/main.rs")), "\u{e7a8}");
        assert_eq!(tool("sub2:read_file"), tool("read_file"));
        assert_eq!(tool("unknown_tool"), "\u{f0493}");
    }
}
