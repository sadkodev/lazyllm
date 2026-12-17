use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

use lazyllm_core::security::RiskLevel;
use lazyllm_core::typed_tool::TypedTool;
use crate::tool_trait::{Tool, ToolResult};
use crate::field_aliases::normalize_field_aliases;

pub struct ReadFileTool;

const READ_FILE_MAX_CHARS: usize = 12_000;
/// Lines from the end of a truncated file shown after the head.
const TAIL_LINES: usize = 8;

/// Renders `content` (or the `start_line..start_line+max_lines` window) within
/// `READ_FILE_MAX_CHARS`. When it doesn't fit, shows the head, the last lines
/// of the file, and exactly how to read the rest.
fn render(file: &str, content: &str, start_line: Option<usize>, max_lines: Option<usize>) -> String {
    let lines: Vec<&str> = content.lines().collect();
    let total = lines.len();
    let ranged = start_line.is_some() || max_lines.is_some();
    let start = start_line.unwrap_or(1).max(1);
    if start > total.max(1) {
        return format!("{file} has {total} lines; start_line={start} is past the end.");
    }
    let end = max_lines.map_or(total, |n| (start - 1 + n.max(1)).min(total));
    let window = &lines[start - 1..end];

    let mut body = String::new();
    let mut shown_until = start - 1;
    for line in window {
        if body.len() + line.len() + 1 > READ_FILE_MAX_CHARS {
            break;
        }
        body.push_str(line);
        body.push('\n');
        shown_until += 1;
    }
    if shown_until == end {
        return if ranged {
            format!("Content of {file} (lines {start}-{end} of {total}):\n{body}")
        } else {
            format!("Content of {file}:\n{body}")
        };
    }

    // Truncated: show the file's last lines too (logs, appended config...).
    let tail_from = total.saturating_sub(TAIL_LINES).max(shown_until);
    let mut out = format!("Content of {file} (lines {start}-{shown_until} of {total}, truncated):\n{body}");
    if tail_from > shown_until {
        out.push_str(&format!("[... lines {}-{} omitted ...]\n", shown_until + 1, tail_from));
        for (i, line) in lines[tail_from..].iter().enumerate() {
            let line: String = line.chars().take(400).collect();
            out.push_str(&format!("{}: {line}\n", tail_from + i + 1));
        }
    }
    out.push_str(&format!(
        "[File has {total} lines. To see more, call read_file with {{\"file\": \"{file}\", \"start_line\": {}, \"max_lines\": 200}}, or search it with shell_command (grep -n).]",
        shown_until + 1
    ));
    out
}

// ── Legacy Tool impl ──

#[async_trait]
impl Tool for ReadFileTool {
    fn name(&self) -> &'static str { "read_file" }

    fn description(&self) -> &'static str {
        "Read a file from disk and return its contents. Use this instead of shell_command (cat) when you need to read a file. Large files are truncated (the head and the last lines are shown); use start_line/max_lines to read a specific range. Paths are relative to the project root."
    }

    fn risk_level(&self) -> RiskLevel { RiskLevel::Safe }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file": { "type": "string", "description": "Path to the file to read. Can be absolute or relative to the project root." },
                "start_line": { "type": "integer", "description": "Optional 1-based first line to read." },
                "max_lines": { "type": "integer", "description": "Optional number of lines to read from start_line." }
            },
            "required": ["file"]
        })
    }

    fn normalize_input(&self, mut input: Value) -> Value {
        normalize_field_aliases(&mut input, &[("path", "file"), ("filepath", "file"), ("filename", "file")]);
        input
    }

    async fn execute(&self, input: Value, root_path: &Path) -> ToolResult {
        let file = input.get("file").and_then(|v| v.as_str()).map(String::from).unwrap_or_default();
        if file.is_empty() {
            return ToolResult::error("ERROR: Missing 'file' parameter. HINT: Provide a file path, e.g. {\"file\": \"path/to/file\"} (relative to the project root)");
        }
        let safe_path = match lazyllm_core::sandbox::Sandbox::resolve_safe_path(root_path, &file) {
            Ok(p) => p,
            Err(reason) => return ToolResult::error(format!("ERROR: Cannot read '{file}': {reason}. HINT: Ensure the path is within the project directory.")),
        };
        match tokio::fs::read_to_string(&safe_path).await {
            Ok(content) => {
                let as_usize = |k: &str| input.get(k).and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))).and_then(|n| usize::try_from(n).ok());
                ToolResult::success(render(&file, &content, as_usize("start_line"), as_usize("max_lines")))
            }
            Err(e) => ToolResult::error(format!("ERROR: Failed to read '{file}': {e}. HINT: Verify the file path exists and is accessible.")),
        }
    }
}

// ── TypedTool implementation (Rig-style type-safe tool) ──

#[derive(Debug, Serialize, Deserialize)]
pub struct ReadFileArgs {
    pub file: String,
}

/// Error type for the typed `read_file` tool.
#[derive(Debug, thiserror::Error)]
pub enum ReadFileError {
    #[error("Missing file parameter")]
    MissingFile,
    #[error("Path sandbox error: {0}")]
    Sandbox(String),
    #[error("IO error: {0}")]
    Io(String),
}

/// Structured output from `read_file`.
#[derive(Debug, Serialize)]
pub struct ReadFileOutput {
    pub file: String,
    pub content: String,
    pub truncated: bool,
    pub omitted_chars: usize,
}

#[async_trait]
impl TypedTool for ReadFileTool {
    const NAME: &'static str = "read_file";
    type Args = ReadFileArgs;
    type Output = ReadFileOutput;
    type Error = ReadFileError;

    fn description(&self) -> &'static str { "Read a file from disk and return its contents." }
    fn risk_level(&self) -> RiskLevel { RiskLevel::Safe }

    fn input_schema(&self) -> Value {
        json!({ "type": "object", "properties": { "file": { "type": "string" } }, "required": ["file"] })
    }

    async fn execute(&self, args: Self::Args, root_path: &Path) -> Result<Self::Output, Self::Error> {
        if args.file.is_empty() {
            return Err(ReadFileError::MissingFile);
        }
        let safe_path = lazyllm_core::sandbox::Sandbox::resolve_safe_path(root_path, &args.file)
            .map_err(|e| ReadFileError::Sandbox(e.to_string()))?;
        let content = tokio::fs::read_to_string(&safe_path)
            .await
            .map_err(|e| ReadFileError::Io(e.to_string()))?;
        let truncated = content.len() > READ_FILE_MAX_CHARS;
        let (display, omitted) = if truncated {
            let cut = &content[..content.ceil_char_boundary(READ_FILE_MAX_CHARS)];
            (cut.to_string(), content.len() - READ_FILE_MAX_CHARS)
        } else {
            (content, 0)
        };
        Ok(ReadFileOutput { file: args.file, content: display, truncated, omitted_chars: omitted })
    }
}

#[cfg(test)]
mod render_tests {
    use super::render;

    fn big() -> String {
        (1..=5000).map(|i| format!("line {i} INFO ok")).collect::<Vec<_>>().join("\n") + "\nline 5001 ERROR code=E-1\n"
    }

    #[test]
    fn small_file_is_returned_whole() {
        assert_eq!(render("a.txt", "x\ny\n", None, None), "Content of a.txt:\nx\ny\n");
    }

    #[test]
    fn truncated_file_shows_tail_and_how_to_continue() {
        let out = render("big.log", &big(), None, None);
        assert!(out.contains("line 1 INFO ok"));
        assert!(out.contains("5001: line 5001 ERROR code=E-1"), "tail missing");
        assert!(out.contains("\"start_line\":"));
        assert!(out.len() < 13_500);
    }

    #[test]
    fn ranges_are_honoured() {
        let out = render("big.log", &big(), Some(4999), Some(10));
        assert!(out.starts_with("Content of big.log (lines 4999-5001 of 5001)"), "{out}");
        assert!(out.contains("E-1"));
        assert!(render("big.log", &big(), Some(9999), None).contains("past the end"));
    }
}
