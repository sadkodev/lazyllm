use crate::domain::context::{ContextMatch, ContextTrigger, Suggestion};
use std::path::Path;
use walkdir::WalkDir;
use glob::glob;

pub struct ContextAnalyzer;

impl ContextAnalyzer {
    /// Finds a trigger at the given cursor position in the text.
    pub fn find_match(text: &str, cursor_pos: usize) -> Option<ContextMatch> {
        if text.is_empty() || cursor_pos == 0 {
            return None;
        }

        // Convertimos a vector de caracteres para manejo seguro de índices
        let chars: Vec<char> = text.chars().collect();
        let cursor_idx = cursor_pos.min(chars.len());
        
        // Obtenemos los caracteres antes del cursor
        let before_cursor = &chars[..cursor_idx];
        
        // Buscamos el inicio de la palabra actual (delimitada por espacios)
        let word_start = before_cursor.iter().rposition(|c| c.is_whitespace()).map(|i| i + 1).unwrap_or(0);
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

    /// Provides suggestions for a file match using glob and walkdir.
    pub fn get_file_suggestions(query: &str, root: &Path) -> Vec<Suggestion> {
        let mut suggestions = Vec::new();
        
        // If it's a glob pattern (contains *)
        if query.contains('*') {
            if let Ok(paths) = glob(&format!("{}/{}", root.display(), query)) {
                for entry in paths.filter_map(Result::ok).take(10) {
                    if let Ok(rel) = entry.strip_prefix(root) {
                        suggestions.push(Suggestion {
                            label: rel.display().to_string(),
                            description: Some("Matched via glob".to_string()),
                            trigger: ContextTrigger::File,
                        });
                    }
                }
            }
            return suggestions;
        }

        // Default: search via WalkDir
        for entry in WalkDir::new(root)
            .into_iter()
            .filter_entry(|e| {
                let name = e.file_name().to_string_lossy();
                // IGNORAR: .git, target, node_modules y archivos ocultos
                !name.starts_with('.') && name != "target" && name != "node_modules"
            })
            .filter_map(Result::ok)
            .filter(|e| !e.file_type().is_dir())
            .take(50) 
        {
            let path_str = entry.path().to_string_lossy();
            if path_str.to_lowercase().contains(&query.to_lowercase()) {
                if let Ok(rel) = entry.path().strip_prefix(root) {
                    suggestions.push(Suggestion {
                        label: rel.display().to_string(),
                        description: None,
                        trigger: ContextTrigger::File,
                    });
                }
            }
            if suggestions.len() >= 15 { break; }
        }

        suggestions
    }
}
