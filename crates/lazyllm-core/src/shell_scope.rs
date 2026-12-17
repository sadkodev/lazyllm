//! Keeps shell commands inside the workspace.
//!
//! `read_file`/`write_file` resolve paths through the sandbox, but a shell
//! command can name any path (`cat ../secret`, `cp x /tmp/y`, `ls ~`). This
//! module finds path arguments that point outside the workspace root.
//!
//! It is a lexical check, not an OS sandbox: it catches what models actually
//! do (relative `..` escapes, absolute paths, `~`/`$HOME`), without blocking
//! search patterns that merely look like paths (`grep "/api/items"`).

use std::path::{Component, Path, PathBuf};

/// Device files that are safe to name from anywhere.
const ALLOWED_OUTSIDE: &[&str] = &["/dev/null", "/dev/stdin", "/dev/stdout", "/dev/stderr", "/dev/tty"];

#[derive(Debug, Clone, PartialEq, Eq)]
struct Token {
    text: String,
    /// First word of a pipeline stage (the executable).
    command_position: bool,
    /// Target of `>`, `>>`, `<` and friends.
    redirect_target: bool,
}

/// Returns the first path argument of `command` that resolves outside `root`,
/// or `None` if the command stays inside the workspace.
#[must_use]
pub fn workspace_escape(command: &str, root: &Path) -> Option<String> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let roots: Vec<PathBuf> = {
        let mut r = vec![normalize(root)];
        if let Ok(c) = std::fs::canonicalize(root) {
            r.push(c);
        }
        r
    };
    let inside = |p: &Path| roots.iter().any(|r| p.starts_with(r));

    for token in tokenize(command) {
        if token.command_position {
            continue;
        }
        let Some(raw) = path_like(&token.text) else { continue };
        let expanded = expand_home(raw, home.as_deref());
        let candidate = if expanded.is_absolute() {
            normalize(&expanded)
        } else if has_parent_component(&expanded) {
            normalize(&root.join(&expanded))
        } else {
            continue;
        };
        if inside(&candidate) || ALLOWED_OUTSIDE.iter().any(|a| candidate == Path::new(a)) {
            continue;
        }
        if let Ok(canon) = std::fs::canonicalize(&candidate)
            && inside(&canon)
        {
            continue;
        }

        let relative_escape = !expanded.is_absolute();
        let from_home = raw.starts_with('~') || raw.starts_with("$HOME") || raw.starts_with("${HOME}");
        let exists = candidate.exists();
        // A new file in an existing directory (`cp x /tmp/y`). The root
        // directory doesn't count: `/ERROR/` is a pattern, not a path.
        let creates_file = candidate.parent().is_some_and(|p| p != Path::new("/") && p.exists());
        // Absolute strings that don't exist are usually search patterns
        // (`grep "/api/items"`), unless output is redirected to them.
        if relative_escape || from_home || exists || creates_file || token.redirect_target {
            return Some(raw.to_string());
        }
    }
    None
}

/// Extracts the path part of an argument: `--file=/x` → `/x`; flags → None.
fn path_like(arg: &str) -> Option<&str> {
    if arg.is_empty() || arg.contains("://") {
        return None;
    }
    if arg.starts_with('-') {
        let (_, value) = arg.split_once('=')?;
        return path_like(value);
    }
    if arg.starts_with('/') || arg.starts_with('~') || arg.starts_with("$HOME") || arg.starts_with("${HOME}") {
        return Some(arg);
    }
    if arg.split('/').any(|c| c == "..") {
        return Some(arg);
    }
    None
}

fn expand_home(raw: &str, home: Option<&Path>) -> PathBuf {
    let Some(home) = home else { return PathBuf::from(raw) };
    for prefix in ["${HOME}", "$HOME", "~"] {
        if let Some(rest) = raw.strip_prefix(prefix)
            && (rest.is_empty() || rest.starts_with('/'))
        {
            return home.join(rest.trim_start_matches('/'));
        }
    }
    PathBuf::from(raw)
}

fn has_parent_component(p: &Path) -> bool {
    p.components().any(|c| c == Component::ParentDir)
}

/// Lexical normalization: resolves `.` and `..` without touching the disk.
fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// Splits a command line into words, honouring quotes and treating
/// `| ; & && ||` as stage separators and `< > >> 2>` as redirections.
fn tokenize(command: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut stage_start = true;
    let mut redirect_next = false;
    let mut chars = command.chars().peekable();

    let mut flush = |word: &mut String, in_word: &mut bool, stage_start: &mut bool, redirect_next: &mut bool| {
        if *in_word {
            let text = std::mem::take(word);
            // `VAR=value cmd` keeps the stage start on `cmd`.
            let is_assignment = *stage_start && text.contains('=') && !text.starts_with('=') && !text.starts_with('/');
            tokens.push(Token { text, command_position: *stage_start && !is_assignment, redirect_target: *redirect_next });
            if !is_assignment && !*redirect_next {
                *stage_start = false;
            }
            *redirect_next = false;
            *in_word = false;
        }
    };

    while let Some(c) = chars.next() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.push(c),
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    in_word = true;
                }
                '\\' => {
                    if let Some(n) = chars.next() {
                        word.push(n);
                        in_word = true;
                    }
                }
                ' ' | '\t' | '\n' => flush(&mut word, &mut in_word, &mut stage_start, &mut redirect_next),
                '|' | ';' | '&' | '(' | ')' => {
                    // `2>&1` style descriptor duplication: not a separator.
                    if c == '&' && word.is_empty() && redirect_next {
                        while chars.peek().is_some_and(char::is_ascii_digit) {
                            chars.next();
                        }
                        redirect_next = false;
                        continue;
                    }
                    flush(&mut word, &mut in_word, &mut stage_start, &mut redirect_next);
                    stage_start = true;
                }
                '<' | '>' => {
                    // A bare fd number before `>` (`2>`) is not a word.
                    if in_word && word.chars().all(|d| d.is_ascii_digit()) {
                        word.clear();
                        in_word = false;
                    } else {
                        flush(&mut word, &mut in_word, &mut stage_start, &mut redirect_next);
                    }
                    while chars.peek().is_some_and(|n| *n == '>' || *n == '<') {
                        chars.next();
                    }
                    redirect_next = true;
                }
                _ => {
                    word.push(c);
                    in_word = true;
                }
            },
        }
    }
    flush(&mut word, &mut in_word, &mut stage_start, &mut redirect_next);
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let ws = dir.path().join("project");
        std::fs::create_dir_all(ws.join("src")).unwrap();
        std::fs::write(ws.join("src/a.rs"), "x").unwrap();
        std::fs::write(dir.path().join("secret.txt"), "s").unwrap();
        (dir, ws)
    }

    #[test]
    fn inside_workspace_is_allowed() {
        let (_d, ws) = fixture();
        for cmd in [
            "ls -la",
            "cat src/a.rs",
            "grep -rn foo src | head -5",
            "find . -name '*.rs' 2>/dev/null",
            "cat ./src/../src/a.rs",
            "grep -rn \"/api/items\" src",
            "awk '/ERROR/ {print}' src/a.rs",
            "curl https://example.test/../x",
            "/usr/bin/env ls",
            "ls 2>&1 | head",
        ] {
            assert_eq!(workspace_escape(cmd, &ws), None, "{cmd}");
        }
        let abs = format!("cat {}/src/a.rs", ws.display());
        assert_eq!(workspace_escape(&abs, &ws), None);
    }

    #[test]
    fn escapes_are_reported() {
        let (_d, ws) = fixture();
        for (cmd, bad) in [
            ("cat ../secret.txt", "../secret.txt"),
            ("rm ../secret.txt", "../secret.txt"),
            ("ls ..", ".."),
            ("cat src/../../secret.txt", "src/../../secret.txt"),
            ("cat /etc/passwd", "/etc/passwd"),
            ("ls ~", "~"),
            ("cat ~/.ssh/id_rsa", "~/.ssh/id_rsa"),
            ("echo x > /tmp/out.txt", "/tmp/out.txt"),
            ("cp src/a.rs /tmp/copy.rs", "/tmp/copy.rs"),
            ("cd / && cat etc/hostname", "/"),
            ("grep --file=../secret.txt x", "../secret.txt"),
            ("cat \"../secret.txt\"", "../secret.txt"),
        ] {
            assert_eq!(workspace_escape(cmd, &ws).as_deref(), Some(bad), "{cmd}");
        }
    }

    #[test]
    fn tokenizer_marks_commands_and_redirects() {
        let t = tokenize("FOO=1 cat a 2>/dev/null | wc -l > out");
        let summary: Vec<(&str, bool, bool)> = t.iter().map(|t| (t.text.as_str(), t.command_position, t.redirect_target)).collect();
        assert_eq!(summary, vec![
            ("FOO=1", false, false),
            ("cat", true, false),
            ("a", false, false),
            ("/dev/null", false, true),
            ("wc", true, false),
            ("-l", false, false),
            ("out", false, true),
        ]);
    }
}
