//! A compact map of the project (files and their top-level symbols) for the
//! system prompt of the coding modes.
//!
//! Without it, every task starts with `tree`, `ls` and `find` calls: model
//! calls spent rediscovering the layout. The map is built once per session
//! and kept unchanged: it sits in the system prompt, and a map that changed
//! after each edit would invalidate the prompt cache of the whole history.

use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use regex::Regex;

/// Files considered at most (large monorepos are cut, in path order).
const MAX_FILES: usize = 3000;
/// Files larger than this are listed but not scanned for symbols.
const MAX_SCAN_BYTES: u64 = 256 * 1024;
/// Symbols listed per file.
const MAX_SYMBOLS: usize = 12;

const SKIP_DIRS: &[&str] = &["target", "node_modules", "dist", "build", ".git", ".next", "__pycache__", "vendor", ".venv", "venv"];
const SKIP_EXT: &[&str] = &[
    "lock", "png", "jpg", "jpeg", "gif", "ico", "svg", "webp", "pdf", "zip", "gz", "tar", "woff", "woff2", "ttf",
    "otf", "mp3", "mp4", "wasm", "so", "dylib", "dll", "exe", "bin", "jar", "class", "pyc",
];

static RUST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s*pub(?:\([^)]*\))?\s+(?:async\s+)?(?:unsafe\s+)?(?:fn|struct|enum|trait|type|mod)\s+([A-Za-z_]\w*)").expect("regex")
});
static JS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^export\s+(?:default\s+)?(?:async\s+)?(?:function\*?|class|const|let|interface|type|enum)\s+([A-Za-z_$][\w$]*)").expect("regex")
});
static PY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^(?:async\s+)?(?:def|class)\s+([A-Za-z_]\w*)").expect("regex"));
static GO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^(?:func\s+(?:\([^)]*\)\s*)?([A-Z]\w*)|type\s+([A-Z]\w*))").expect("regex")
});

/// The project's files, relative to `root`: `git ls-files` when it is a
/// repository (honours .gitignore), else a directory walk.
fn project_files(root: &Path) -> Vec<String> {
    let from_git = Command::new("git")
        .args(["ls-files", "--cached", "--others", "--exclude-standard"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect::<Vec<_>>());
    let mut files = from_git.unwrap_or_else(|| {
        walkdir::WalkDir::new(root)
            .max_depth(8)
            .into_iter()
            .filter_entry(|e| !e.file_name().to_str().is_some_and(|n| SKIP_DIRS.contains(&n) || (n.starts_with('.') && n.len() > 1)))
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
            .filter_map(|e| e.path().strip_prefix(root).ok().map(|p| p.to_string_lossy().to_string()))
            .collect()
    });
    files.retain(|f| {
        let skipped_dir = f.split('/').any(|part| SKIP_DIRS.contains(&part));
        let ext = f.rsplit('.').next().unwrap_or("");
        !skipped_dir && !SKIP_EXT.contains(&ext)
    });
    files.sort();
    files.truncate(MAX_FILES);
    files
}

/// Top-level public symbols of a source file, in order.
fn symbols(path: &str, source: &str) -> Vec<String> {
    let ext = path.rsplit('.').next().unwrap_or("");
    let re: &Regex = match ext {
        "rs" => &RUST,
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" => &JS,
        "py" => &PY,
        "go" => &GO,
        _ => return Vec::new(),
    };
    let mut out: Vec<String> = Vec::new();
    for caps in re.captures_iter(source) {
        let Some(name) = caps.iter().skip(1).flatten().next() else { continue };
        let name = name.as_str();
        if !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
        if out.len() > MAX_SYMBOLS {
            break;
        }
    }
    out
}

/// The map as prompt text, at most `budget` chars; empty when there is
/// nothing to list. Over budget, symbols are dropped first, then files.
#[must_use]
pub fn build(root: &Path, budget: usize) -> String {
    let files = project_files(root);
    if files.is_empty() || budget < 200 {
        return String::new();
    }
    let entries: Vec<(String, Vec<String>)> = files
        .into_iter()
        .map(|f| {
            let full = root.join(&f);
            let syms = std::fs::metadata(&full)
                .ok()
                .filter(|m| m.len() <= MAX_SCAN_BYTES)
                .and_then(|_| std::fs::read_to_string(&full).ok())
                .map(|src| symbols(&f, &src))
                .unwrap_or_default();
            (f, syms)
        })
        .collect();
    render(&entries, budget)
}

/// Two parts within `budget`: every file grouped by directory (paths are the
/// part the model needs most), then the public symbols of as many files as
/// still fit, shallowest paths first.
fn render(entries: &[(String, Vec<String>)], budget: usize) -> String {
    use std::collections::BTreeMap;
    let mut dirs: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (path, _) in entries {
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", path.as_str()));
        dirs.entry(dir).or_default().push(name);
    }
    let mut out = String::new();
    let dir_count = dirs.len();
    for (i, (dir, names)) in dirs.iter().enumerate() {
        let line = if dir.is_empty() { format!("./: {}\n", names.join(", ")) } else { format!("{dir}/: {}\n", names.join(", ")) };
        if out.len() + line.len() > budget {
            out.push_str(&format!("… and {} more directories\n", dir_count - i));
            return out;
        }
        out.push_str(&line);
    }

    let mut with_symbols: Vec<&(String, Vec<String>)> = entries.iter().filter(|(_, s)| !s.is_empty()).collect();
    with_symbols.sort_by_key(|(p, _)| (p.matches('/').count(), p.clone()));
    let mut header = false;
    for (path, syms) in with_symbols {
        let more = if syms.len() > MAX_SYMBOLS { ", …" } else { "" };
        let line = format!("{path}: {}{more}\n", syms.iter().take(MAX_SYMBOLS).cloned().collect::<Vec<_>>().join(", "));
        let needed = line.len() + if header { 0 } else { "Public symbols:\n".len() };
        if out.len() + needed > budget {
            continue; // a shorter line further down may still fit
        }
        if !header {
            out.push_str("Public symbols:\n");
            header = true;
        }
        out.push_str(&line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_public_top_level_symbols() {
        let rs = "pub fn run() {}\nfn private() {}\npub(crate) struct Loop;\npub async fn go() {}\n    pub fn method(&self) {}\n";
        assert_eq!(symbols("a.rs", rs), ["run", "Loop", "go", "method"]);
        let ts = "export function a() {}\nexport default class B {}\nconst c = 1;\nexport const d = 2;\n";
        assert_eq!(symbols("a.ts", ts), ["a", "B", "d"]);
        let py = "def top():\n    def inner(): pass\nclass K:\n    pass\n";
        assert_eq!(symbols("a.py", py), ["top", "K"]);
        assert_eq!(symbols("a.go", "func Run() {}\nfunc (s *S) Do() {}\nfunc helper() {}\ntype Thing struct{}\n"), ["Run", "Do", "Thing"]);
        assert!(symbols("README.md", "# pub fn x").is_empty());
    }

    #[test]
    fn files_first_then_symbols_within_budget() {
        let entries: Vec<(String, Vec<String>)> = (0..50)
            .map(|i| (format!("src/mod{}/file{i}.rs", i % 5), vec!["alpha".into(), "beta".into()]))
            .collect();
        let full = render(&entries, 10_000);
        assert!(full.contains("src/mod0/: file0.rs, file5.rs"), "{full}");
        assert!(full.contains("Public symbols:\nsrc/mod0/file0.rs: alpha, beta"), "{full}");
        // Tight budget: every directory and file first, symbols only as room allows.
        let tight = render(&entries, 700);
        assert!(tight.contains("src/mod4/: file4.rs"), "{tight}");
        assert!(tight.len() <= 700 && tight.matches("alpha").count() < 50, "{tight}");
        let cut = render(&entries, 150);
        assert!(cut.contains("more directories"), "{cut}");
    }

    #[test]
    fn maps_this_repository() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let map = build(root, 20_000);
        assert!(map.contains("src/: ") && map.contains("repo_map.rs"), "{}", &map[..map.len().min(500)]);
        assert!(map.contains("src/repo_map.rs: build"), "{map}");
        assert!(!map.contains("target/"));
    }
}
