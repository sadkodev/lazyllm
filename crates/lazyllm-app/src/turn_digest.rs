//! What an agent turn keeps in the conversation history.
//!
//! The raw tool messages of a turn (file contents, command output) are only
//! useful while the turn runs. Kept in history they cost tokens on every later
//! turn and lose their pairing with the call that produced them (history
//! messages carry no tool-call ids), so later turns see orphan results. A turn
//! is stored instead as its final answer plus one compact digest of what the
//! agent did. The full output stays visible in the activity panel (`T`).

use std::collections::HashMap;
use std::fmt::Write as _;

use lazyllm_core::llm::LlmMessage;
use lazyllm_core::message::MessageRole;
use serde_json::Value;

/// First line of every digest; also how a digest is recognised.
pub const DIGEST_HEADER: &str = "[Actions in the previous turn. Their outputs are not kept: re-read or re-run if you need exact content.]";

const MAX_LINES: usize = 40;
const PREVIEW: usize = 100;

/// One line per tool call of the turn, or `None` when no tool ran.
#[must_use]
pub fn turn_digest(messages: &[LlmMessage]) -> Option<String> {
    let results: HashMap<&str, &str> = messages
        .iter()
        .filter(|m| m.role == MessageRole::Tool)
        .filter_map(|m| Some((m.tool_call_id.as_deref()?, m.content.as_str())))
        .collect();
    let mut lines = Vec::new();
    for (i, m) in messages.iter().enumerate() {
        let Some(calls) = m.tool_calls.as_ref().filter(|c| !c.is_empty()) else { continue };
        // Results follow their calls in order; match by id when there is one.
        let mut following = messages[i + 1..].iter().take_while(|n| n.role == MessageRole::Tool);
        for call in calls {
            let positional = following.next().map(|n| n.content.as_str());
            let result = call.id.as_deref().and_then(|id| results.get(id).copied()).or(positional).unwrap_or("");
            lines.push(describe(&call.name, &call.arguments, result));
        }
    }
    if lines.is_empty() {
        return None;
    }
    let mut out = String::from(DIGEST_HEADER);
    let extra = lines.len().saturating_sub(MAX_LINES);
    for line in lines.iter().take(MAX_LINES) {
        let _ = write!(out, "\n- {line}");
    }
    if extra > 0 {
        let _ = write!(out, "\n- … and {extra} more");
    }
    Some(out)
}

/// True for a message written by `turn_digest`.
#[must_use]
pub fn is_digest(content: &str) -> bool {
    content.starts_with(DIGEST_HEADER)
}

fn arg<'a>(args: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter().find_map(|k| args.get(*k).and_then(Value::as_str)).unwrap_or("?")
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() > max {
        format!("{}…", s.chars().take(max).collect::<String>())
    } else {
        s.to_string()
    }
}

fn first_line(s: &str) -> &str {
    s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("")
}

/// Refusals and failures written by the harness or the tools.
fn failure(result: &str) -> Option<String> {
    let line = first_line(result);
    let failed = ["BLOCKED", "Not executed", "Error", "error:", "Permission denied", "Denied", "Tool error"]
        .iter()
        .any(|p| line.starts_with(p));
    failed.then(|| clip(line, PREVIEW))
}

fn describe(name: &str, args: &Value, result: &str) -> String {
    match name {
        "read_file" | "nvim_read_file" => {
            let file = arg(args, &["file", "path", "filepath", "filename"]);
            if let Some(err) = failure(result) {
                return format!("read `{file}` → {err}");
            }
            // "Content of f (lines 1-200 of 950, truncated)" or plain content.
            let total = first_line(result)
                .split_once("(lines ")
                .and_then(|(_, rest)| rest.split_once(" of "))
                .and_then(|(_, rest)| rest.split(|c: char| !c.is_ascii_digit()).next())
                .filter(|n| !n.is_empty())
                .map_or_else(|| result.lines().count().to_string(), str::to_string);
            format!("read `{file}` ({total} lines)")
        }
        "shell_command" => {
            let cmd = clip(arg(args, &["command"]), PREVIEW);
            if let Some(err) = failure(result) {
                return format!("ran `{cmd}` → {err}");
            }
            let code = result
                .lines()
                .find_map(|l| l.strip_prefix("exit_code="))
                .map_or_else(String::new, |c| format!(" → exit {c}"));
            let stdout = result.split_once("--- stdout ---\n").map_or(result, |(_, s)| s);
            let head = first_line(stdout);
            if head.is_empty() || head.starts_with("exit_code=") {
                format!("ran `{cmd}`{code}")
            } else {
                format!("ran `{cmd}`{code}: {}", clip(head, PREVIEW))
            }
        }
        "write_file" | "replace_in_file" => {
            let file = arg(args, &["file", "path", "filepath", "filename"]);
            let verb = if name == "write_file" { "wrote" } else { "edited" };
            match failure(result) {
                Some(err) => format!("{verb} `{file}` → {err}"),
                None => format!("{verb} `{file}`"),
            }
        }
        _ => {
            let preview = clip(&args.to_string(), 60);
            match failure(result) {
                Some(err) => format!("{name} {preview} → {err}"),
                None => format!("{name} {preview}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lazyllm_core::llm::NativeToolCall;
    use serde_json::json;

    fn call(id: &str, name: &str, args: Value) -> NativeToolCall {
        NativeToolCall { id: Some(id.into()), name: name.into(), arguments: args }
    }

    fn assistant(calls: Vec<NativeToolCall>) -> LlmMessage {
        LlmMessage { role: MessageRole::Assistant, content: String::new(), tool_call_id: None, tool_name: None, tool_calls: Some(calls) }
    }

    fn tool(id: &str, content: &str) -> LlmMessage {
        LlmMessage { role: MessageRole::Tool, content: content.into(), tool_call_id: Some(id.into()), tool_name: None, tool_calls: None }
    }

    #[test]
    fn summarises_reads_commands_edits_and_refusals() {
        let messages = vec![
            assistant(vec![
                call("1", "read_file", json!({"file": "src/main.rs"})),
                call("2", "shell_command", json!({"command": "git log --oneline -3"})),
            ]),
            tool("1", "Content of src/main.rs (lines 1-200 of 950, truncated):\nfn main() {}"),
            tool("2", "exit_code=0\nstdout_bytes=40\nstderr_bytes=0\n--- stdout ---\na0ec9b6 feat: guard\n6415139 x\n"),
            assistant(vec![
                call("3", "shell_command", json!({"command": "rm -rf x"})),
                call("4", "replace_in_file", json!({"file": "src/lib.rs"})),
            ]),
            tool("3", "BLOCKED (read-only mode): `rm` is not a known read-only command."),
            tool("4", "Replaced 1 occurrence"),
        ];
        let digest = turn_digest(&messages).unwrap();
        assert!(is_digest(&digest));
        assert!(digest.contains("read `src/main.rs` (950 lines)"), "{digest}");
        assert!(digest.contains("ran `git log --oneline -3` → exit 0: a0ec9b6 feat: guard"), "{digest}");
        assert!(digest.contains("ran `rm -rf x` → BLOCKED"), "{digest}");
        assert!(digest.contains("edited `src/lib.rs`"), "{digest}");
        assert_eq!(digest.lines().count(), 5);
    }

    #[test]
    fn no_tools_no_digest() {
        let text = LlmMessage { role: MessageRole::Assistant, content: "hi".into(), tool_call_id: None, tool_name: None, tool_calls: None };
        assert_eq!(turn_digest(&[text]), None);
    }

    #[test]
    fn long_turns_are_capped() {
        let mut messages = Vec::new();
        for i in 0..50 {
            messages.push(assistant(vec![call(&i.to_string(), "read_file", json!({"file": format!("f{i}")}))]));
            messages.push(tool(&i.to_string(), "x"));
        }
        let digest = turn_digest(&messages).unwrap();
        assert!(digest.ends_with("… and 10 more"), "{digest}");
    }
}
