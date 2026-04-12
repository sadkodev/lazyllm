use crate::domain::context::{ContextMatch, ContextTrigger, Suggestion};
use glob::glob;
use std::path::Path;
use walkdir::WalkDir;

pub struct ContextAnalyzer;

fn file_type_label(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "rs" => "Rust",
        "toml" => "Config",
        "json" => "JSON",
        "yaml" | "yml" => "YAML",
        "md" => "Markdown",
        "py" => "Python",
        "js" | "mjs" => "JavaScript",
        "ts" | "tsx" => "TypeScript",
        "jsx" => "JSX",
        "css" | "scss" | "sass" => "CSS",
        "html" => "HTML",
        "go" => "Go",
        "java" => "Java",
        "c" | "h" => "C",
        "cpp" | "cc" | "cxx" | "hpp" => "C++",
        "sh" | "bash" => "Shell",
        "sql" => "SQL",
        "dockerfile" | "docker" => "Docker",
        "lock" => "Lockfile",
        "mod" => "Go Module",
        "sum" => "Checksum",
        "proto" => "Protobuf",
        "wasm" => "WebAssembly",
        "xml" => "XML",
        "csv" => "CSV",
        "txt" => "Text",
        "log" => "Log",
        "ini" | "cfg" | "conf" => "Config",
        "svg" => "SVG",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" => "Image",
        "ttf" | "otf" | "woff" | "woff2" => "Font",
        _ if path.file_name().and_then(|n| n.to_str()) == Some("Makefile") => "Makefile",
        _ if path.file_name().and_then(|n| n.to_str()) == Some("Dockerfile") => "Docker",
        _ if path.file_name().and_then(|n| n.to_str()) == Some("Cargo.toml") => "Manifest",
        _ if path.file_name().and_then(|n| n.to_str()) == Some("Cargo.lock") => "Lockfile",
        _ => "File",
    }
}

fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn file_description(path: &Path) -> Option<String> {
    let type_label = file_type_label(path);
    let size = path.metadata().ok().map(|m| format_size(m.len()));
    match size {
        Some(s) => Some(format!("{} · {}", type_label, s)),
        None => Some(type_label.to_string()),
    }
}

impl ContextAnalyzer {
    pub fn find_match(text: &str, cursor_pos: usize) -> Option<ContextMatch> {
        if text.is_empty() || cursor_pos == 0 {
            return None;
        }

        let chars: Vec<char> = text.chars().collect();
        let cursor_idx = cursor_pos.min(chars.len());

        let before_cursor = &chars[..cursor_idx];

        let word_start = before_cursor
            .iter()
            .rposition(|c| c.is_whitespace())
            .map(|i| i + 1)
            .unwrap_or(0);
        let word_chars = &before_cursor[word_start..];

        if word_chars.is_empty() {
            return None;
        }

        let trigger = match word_chars[0] {
            '@' => ContextTrigger::File,
            '/' => ContextTrigger::Command,
            '$' => ContextTrigger::Lsp,
            '#' => ContextTrigger::Tag,
            _ => return None,
        };

        Some(ContextMatch {
            trigger,
            query: word_chars[1..].iter().collect(),
            range: (word_start, cursor_idx),
        })
    }

    pub fn get_file_suggestions(query: &str, root: &Path) -> Vec<Suggestion> {
        let mut suggestions = Vec::new();

        if query.contains('*') {
            if let Ok(paths) = glob(&format!("{}/{}", root.display(), query)) {
                for entry in paths.filter_map(Result::ok).take(10) {
                    if let Ok(rel) = entry.strip_prefix(root) {
                        suggestions.push(Suggestion {
                            label: rel.display().to_string(),
                            description: file_description(&entry),
                            trigger: ContextTrigger::File,
                        });
                    }
                }
            }
            return suggestions;
        }

        let query_lower = query.to_lowercase();
        for entry in WalkDir::new(root)
            .into_iter()
            .filter_entry(|e| {
                let name = e.file_name().to_string_lossy();
                !name.starts_with('.') && name != "target" && name != "node_modules"
            })
            .filter_map(Result::ok)
            .filter(|e| !e.file_type().is_dir())
            .take(100)
        {
            let path_str = entry.path().to_string_lossy();
            if path_str.to_lowercase().contains(&query_lower) {
                if let Ok(rel) = entry.path().strip_prefix(root) {
                    suggestions.push(Suggestion {
                        label: rel.display().to_string(),
                        description: file_description(entry.path()),
                        trigger: ContextTrigger::File,
                    });
                }
            }
            if suggestions.len() >= 15 {
                break;
            }
        }

        suggestions
    }
}
