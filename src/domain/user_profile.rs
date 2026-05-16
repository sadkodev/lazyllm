use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UserProfile {
    pub workspace_name: String,
    pub languages: LanguagePrefs,
    pub patterns: PatternPrefs,
    pub projects: ProjectMeta,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LanguagePrefs {
    pub detected: Vec<String>,
    pub primary: Option<String>,
    pub frequency_ranks: Vec<(String, u32)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PatternPrefs {
    pub preferred_architectures: Vec<(String, u32)>,
    pub preferred_libraries: Vec<(String, u32)>,
    pub code_style_tendencies: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectMeta {
    pub project_types: HashSet<String>,
    pub typical_dependencies: Vec<(String, u32)>,
    pub build_systems: Vec<String>,
}

impl UserProfile {
    pub fn new(workspace_name: impl Into<String>) -> Self {
        Self {
            workspace_name: workspace_name.into(),
            ..Default::default()
        }
    }

    pub fn to_context_summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(ref primary) = self.languages.primary {
            parts.push(format!("Preferred language: {}", primary));
        }
        if !self.languages.detected.is_empty() {
            let langs: Vec<String> = self.languages.detected.iter().take(3).cloned().collect();
            parts.push(format!("Languages: {}", langs.join(", ")));
        }
        if !self.patterns.preferred_architectures.is_empty() {
            let archs: Vec<String> = self.patterns.preferred_architectures.iter()
                .take(3)
                .map(|(a, _)| a.clone())
                .collect();
            parts.push(format!("Architectures: {}", archs.join(", ")));
        }
        if !self.projects.project_types.is_empty() {
            let types: Vec<String> = self.projects.project_types.iter().cloned().collect();
            parts.push(format!("Project types: {}", types.join(", ")));
        }
        format!("[User Context] {}", parts.join(" | "))
    }

    pub fn ingest_turn(&mut self, _role: &str, content: &str) {
        let lower = content.to_lowercase();
        let words: Vec<&str> = lower.split_whitespace().collect();

        for word in &words {
            let lang = match *word {
                "rust" | "cargo" | "toml" => Some("Rust".to_string()),
                "typescript" | "ts" | "deno" => Some("TypeScript".to_string()),
                "javascript" | "js" | "node" | "npm" => Some("JavaScript".to_string()),
                "python" | "pip" | "requirements" => Some("Python".to_string()),
                "go" | "golang" => Some("Go".to_string()),
                "cpp" | "c++" | "cc" => Some("C++".to_string()),
                "zig" => Some("Zig".to_string()),
                "elixir" | "phoenix" => Some("Elixir".to_string()),
                _ => None,
            };
            if let Some(l) = lang {
                if !self.languages.detected.contains(&l) {
                    self.languages.detected.push(l.clone());
                }
            }
        }

        if self.languages.primary.is_none() && !self.languages.detected.is_empty() {
            self.languages.primary = self.languages.detected.first().cloned();
        }
    }
}
