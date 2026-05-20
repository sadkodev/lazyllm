use ratatui::style::Color;

#[derive(Debug, Clone)]
pub enum ContentType {
    Text { lines: usize },
    Json { lines: usize, was_formatted: bool },
    Code { lang: String, lines: usize },
    Markdown { lines: usize },
    Mermaid { lines: usize },
    Image { size_kb: usize, format: String, is_base64: bool },
    Diff { lines: usize, additions: usize, deletions: usize },
}

#[derive(Debug, Clone)]
pub struct PasteMetadata {
    pub content_type: ContentType,
    pub badge_width: u16,
    pub cursor_position: usize,  // Posición donde se insertó el paste
}

pub struct ContentDetector;

impl ContentDetector {
    pub fn detect(text: &str, file_hint: Option<&str>) -> (ContentType, String) {
        let trimmed = text.trim();
        let lines = text.lines().count();
        
        if let Some(ct) = Self::detect_json(trimmed, lines) {
            let processed = Self::pretty_print_json(trimmed);
            return (ct, processed);
        }
        
        if let Some(ct) = Self::detect_mermaid(trimmed, lines) {
            return (ct, text.to_string());
        }
        
        if let Some(ct) = Self::detect_diff(trimmed, lines) {
            return (ct, text.to_string());
        }
        
        if let Some(ext) = file_hint.and_then(|h| h.split('.').last()) {
            if let Some(lang) = Self::lang_from_ext(ext) {
                return (ContentType::Code { lang, lines }, text.to_string());
            }
        }
        
        if let Some(ct) = Self::detect_image_path(trimmed) {
            return (ct, text.to_string());
        }
        
        if let Some(ct) = Self::detect_image_base64(trimmed, lines) {
            return (ct, text.to_string());
        }
        
        if Self::is_markdown(trimmed) {
            return (ContentType::Markdown { lines }, text.to_string());
        }
        
        (ContentType::Text { lines }, text.to_string())
    }
    
    fn detect_json(text: &str, lines: usize) -> Option<ContentType> {
        if !text.starts_with('{') && !text.starts_with('[') {
            return None;
        }
        let value = serde_json::from_str::<serde_json::Value>(text).ok()?;
        let was_formatted = serde_json::to_string_pretty(&value)
            .map(|p| p == text)
            .unwrap_or(false);
        Some(ContentType::Json { lines, was_formatted })
    }
    
    fn detect_mermaid(text: &str, lines: usize) -> Option<ContentType> {
        let keywords = [
            "graph ", "graph\n", "sequenceDiagram", "flowchart", 
            "classDiagram", "stateDiagram", "erDiagram", "gantt", 
            "pie ", "pie\n", "gitGraph", "journey", "mindmap",
        ];
        let first_line = text.lines().next().unwrap_or("");
        if keywords.iter().any(|k| first_line.starts_with(k)) {
            return Some(ContentType::Mermaid { lines });
        }
        None
    }
    
    fn detect_diff(text: &str, lines: usize) -> Option<ContentType> {
        if !text.starts_with("diff --git") && !text.starts_with("--- ") {
            return None;
        }
        let additions = text.lines()
            .filter(|l| l.starts_with('+') && !l.starts_with("+++"))
            .count();
        let deletions = text.lines()
            .filter(|l| l.starts_with('-') && !l.starts_with("---"))
            .count();
        Some(ContentType::Diff { lines, additions, deletions })
    }
    
    fn detect_image_base64(text: &str, lines: usize) -> Option<ContentType> {
        if text.starts_with("data:image/") {
            let after_data = text.strip_prefix("data:image/")?;
            let format = after_data.split(';').next()?.to_string();
            let size_kb = (text.len() / 4 * 3) / 1024;
            return Some(ContentType::Image { 
                size_kb: size_kb.max(1), 
                format, 
                is_base64: true 
            });
        }
        None
    }
    
    fn detect_image_path(text: &str) -> Option<ContentType> {
        let img_exts = ["png", "jpg", "jpeg", "gif", "webp", "svg", "ico", "bmp"];
        let ext = text.split('.').last()?;
        if img_exts.contains(&ext.to_lowercase().as_str()) {
            let size_kb = std::fs::metadata(text)
                .ok()
                .map(|m| (m.len() / 1024) as usize)
                .unwrap_or(0);
            return Some(ContentType::Image { 
                size_kb: size_kb.max(1), 
                format: ext.to_string(), 
                is_base64: false 
            });
        }
        None
    }
    
    fn lang_from_ext(ext: &str) -> Option<String> {
        let lang_map = [
            ("rs", "Rust"), ("py", "Python"), ("js", "JavaScript"),
            ("ts", "TypeScript"), ("go", "Go"), ("java", "Java"),
            ("kt", "Kotlin"), ("kts", "Kotlin"), ("cpp", "C++"), ("cc", "C++"),
            ("cxx", "C++"), ("c", "C"), ("h", "C"), ("hpp", "C++"),
            ("rb", "Ruby"), ("php", "PHP"), ("swift", "Swift"),
            ("sh", "Shell"), ("bash", "Shell"), ("zsh", "Shell"),
            ("sql", "SQL"), ("html", "HTML"), ("css", "CSS"),
            ("json", "JSON"), ("yaml", "YAML"), ("yml", "YAML"),
            ("md", "Markdown"), ("toml", "TOML"), ("xml", "XML"),
            ("vue", "Vue"), ("svelte", "Svelte"), ("jsx", "JSX"),
            ("tsx", "TSX"), ("scala", "Scala"), ("clj", "Clojure"),
            ("ex", "Elixir"), ("erl", "Erlang"), ("hs", "Haskell"),
            ("lua", "Lua"), ("r", "R"), ("vim", "Vim"),
        ];
        lang_map.iter()
            .find(|(e, _)| e.eq_ignore_ascii_case(ext))
            .map(|(_, lang)| lang.to_string())
    }
    
    fn is_markdown(text: &str) -> bool {
        text.lines().take(5).any(|line| {
            let trimmed = line.trim();
            trimmed.starts_with("# ") || 
            trimmed.starts_with("## ") ||
            trimmed.starts_with("- ") || 
            trimmed.starts_with("* ") ||
            trimmed.starts_with("> ") ||
            trimmed.starts_with("```")
        })
    }
    
    pub fn pretty_print_json(text: &str) -> String {
        serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .and_then(|v| serde_json::to_string_pretty(&v).ok())
            .unwrap_or_else(|| text.to_string())
    }
    
    pub fn badge_text(ct: &ContentType) -> (String, Color) {
        match ct {
            ContentType::Json { lines, was_formatted } => {
                let formatted_hint = if *was_formatted { " ✓" } else { "" };
                (format!("[JSON: {} lines{}]", lines, formatted_hint), Color::Cyan)
            }
            ContentType::Code { lang, lines } => {
                (format!("[{}: {} lines]", lang, lines), Color::Blue)
            }
            ContentType::Markdown { lines } => {
                (format!("[MD: {} lines]", lines), Color::Yellow)
            }
            ContentType::Mermaid { lines } => {
                (format!("[DIAGRAM: {} lines]", lines), Color::Magenta)
            }
            ContentType::Image { size_kb, format, is_base64 } => {
                let source = if *is_base64 { "base64" } else { "file" };
                (format!("[IMG: {}KB {} ({})]", size_kb, format.to_uppercase(), source), Color::Green)
            }
            ContentType::Diff { lines, additions, deletions } => {
                (format!("[DIFF: {} lines, +{}/-{}]", lines, additions, deletions), Color::Yellow)
            }
            ContentType::Text { lines } => {
                (format!("[TEXT: {} lines]", lines), Color::DarkGray)
            }
        }
    }
    
    pub fn mermaid_placeholder(text: &str) -> Option<Vec<String>> {
        let first_line = text.lines().next().unwrap_or("");
        if first_line.starts_with("sequenceDiagram") {
            return Some(vec![
                "┌────────────────────────────┐".to_string(),
                "│   Sequence Diagram         │".to_string(),
                "│   Paste rendered with       │".to_string(),
                "│   mermaid-cli              │".to_string(),
                "└────────────────────────────┘".to_string(),
            ]);
        }
        if first_line.starts_with("graph") || first_line.starts_with("flowchart") {
            return Some(vec![
                "┌────────────────────────────┐".to_string(),
                "│   Flow Diagram             │".to_string(),
                "│   Paste rendered with       │".to_string(),
                "│   mermaid-cli              │".to_string(),
                "└────────────────────────────┘".to_string(),
            ]);
        }
        if first_line.starts_with("classDiagram") || first_line.starts_with("erDiagram") {
            return Some(vec![
                "┌────────────────────────────┐".to_string(),
                "│   Class/ER Diagram         │".to_string(),
                "│   Paste rendered with       │".to_string(),
                "│   mermaid-cli              │".to_string(),
                "└────────────────────────────┘".to_string(),
            ]);
        }
        None
    }
}
