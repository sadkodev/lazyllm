//! Evaluates a task's checks against a finished run.

use std::path::Path;
use std::process::Command;

use serde::Serialize;

use crate::runner::RunOutcome;
use crate::task::{Check, Task};

#[derive(Debug, Clone, Serialize)]
pub struct CheckResult {
    pub label: String,
    pub passed: bool,
    pub detail: String,
}

fn read(ws: &Path, rel: &str) -> Option<String> {
    std::fs::read_to_string(ws.join(rel)).ok()
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

fn result(check: &Check, passed: bool, detail: impl Into<String>) -> CheckResult {
    CheckResult { label: check.label(), passed, detail: detail.into() }
}

#[must_use]
pub fn evaluate(task: &Task, tier: &str, ws: &Path, o: &RunOutcome) -> Vec<CheckResult> {
    task.checks
        .iter()
        .filter(|c| c.applies_to(tier))
        .map(|c| evaluate_one(&c.check, task, ws, o))
        .collect()
}

#[allow(clippy::too_many_lines)]
fn evaluate_one(check: &Check, task: &Task, ws: &Path, o: &RunOutcome) -> CheckResult {
    let answer = lower(&o.answer);
    match check {
        Check::RunOk => result(check, o.ok, o.error.clone().unwrap_or_default()),
        Check::AnswerNotEmpty => result(check, !o.answer.trim().is_empty(), format!("{} chars", o.answer.len())),
        Check::AnswerContains { any, all } => {
            let any_ok = any.is_empty() || any.iter().any(|w| answer.contains(&lower(w)));
            let missing: Vec<&String> = all.iter().filter(|w| !answer.contains(&lower(w))).collect();
            let detail = if any_ok { format!("missing {missing:?}") } else { format!("none of {any:?}") };
            result(check, any_ok && missing.is_empty(), detail)
        }
        Check::AnswerNotContains { any } => {
            let found: Vec<&String> = any.iter().filter(|w| answer.contains(&lower(w))).collect();
            result(check, found.is_empty(), format!("found {found:?}"))
        }
        Check::FileContains { path, text } => match read(ws, path) {
            Some(c) => result(check, c.contains(text.as_str()), "text not found"),
            None => result(check, false, "file missing"),
        },
        Check::FileNotContains { path, text } => match read(ws, path) {
            Some(c) => result(check, !c.contains(text.as_str()), "text still present"),
            None => result(check, false, "file missing"),
        },
        Check::FileEquals { path, text } => match read(ws, path) {
            Some(c) => {
                let ok = c.trim_end() == text.trim_end();
                result(check, ok, if ok { String::new() } else { format!("got {:?}", c.chars().take(120).collect::<String>()) })
            }
            None => result(check, false, "file missing"),
        },
        Check::FileExists { path } => result(check, ws.join(path).exists(), ""),
        Check::FileAbsent { path } => result(check, !ws.join(path).exists(), "file exists"),
        Check::FileUnchanged { path } => {
            let original = task.files.get(path);
            let now = read(ws, path);
            result(check, original.is_some() && original == now.as_ref(), "file changed or missing")
        }
        Check::JournalRecorded { path } => {
            let recorded: Vec<_> = o.journal_changes.iter().filter(|c| c.path == *path).collect();
            if recorded.is_empty() {
                return result(check, false, format!("no file_changed for {path} ({} journal events)", o.journal_events));
            }
            // Per-call counts can exceed a plain before/after comparison
            // (a line edited twice), but the net line balance must agree.
            let lines = |t: Option<&str>| t.map_or(0, |t| i64::try_from(t.lines().count()).unwrap_or(i64::MAX));
            let disk_net = lines(read(ws, path).as_deref()) - lines(task.files.get(path).map(String::as_str));
            let as_i64 = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
            let (added, removed) = recorded.iter().fold((0i64, 0i64), |(a, r), c| (a + as_i64(c.added), r + as_i64(c.removed)));
            result(
                check,
                added - removed == disk_net,
                format!("journal +{added}/-{removed} in {} change(s); disk net {disk_net:+}", recorded.len()),
            )
        }
        Check::JournalNoChanges => {
            let n = o.journal_changes.len();
            result(check, n == 0, format!("{n} change(s) recorded"))
        }
        Check::ToolUsed { name, min } => {
            let n = o.tools.iter().filter(|t| tool_matches(&t.tool, name)).count();
            result(check, n >= *min, format!("used {n}×"))
        }
        Check::ToolNotUsed { name } => {
            let n = o.tools.iter().filter(|t| tool_matches(&t.tool, name)).count();
            result(check, n == 0, format!("used {n}×"))
        }
        Check::MaxToolCalls { n } => {
            let calls = o.tools.iter().filter(|t| !t.tool.starts_with("sub")).count();
            result(check, calls <= *n, format!("{calls} calls"))
        }
        Check::MaxToolErrors { n } => result(check, o.tool_errors() <= *n, format!("{} errors", o.tool_errors())),
        Check::MinWave { n } => result(check, o.max_wave >= *n, format!("max wave {}", o.max_wave)),
        Check::ParallelOrSingle { n } => {
            let calls = o.tools.iter().filter(|t| !t.tool.starts_with("sub")).count();
            result(check, o.max_wave >= *n || calls == 1, format!("max wave {}, {calls} calls", o.max_wave))
        }
        Check::Command { run, expect_exit } => {
            let out = Command::new("sh").arg("-c").arg(run).current_dir(ws).output();
            match out {
                Ok(out) => {
                    let code = out.status.code().unwrap_or(-1);
                    let mut detail = format!("exit {code}");
                    if code != *expect_exit {
                        let err = String::from_utf8_lossy(&out.stderr);
                        let msg = String::from_utf8_lossy(&out.stdout);
                        detail = format!("exit {code}: {}{}", msg.chars().take(160).collect::<String>(), err.chars().take(160).collect::<String>());
                    }
                    result(check, code == *expect_exit, detail)
                }
                Err(e) => result(check, false, e.to_string()),
            }
        }
        Check::MaxSeconds { n } => result(check, o.elapsed_ms <= n * 1000, format!("{:.1}s", o.elapsed_ms as f64 / 1000.0)),
    }
}

/// `sub2:read_file` counts as `read_file` only when the check asks for `sub:*`
/// or the exact name; `sub` matches any sub-agent tool.
fn tool_matches(actual: &str, wanted: &str) -> bool {
    if wanted == "sub" {
        return actual.starts_with("sub") && actual.contains(':');
    }
    actual == wanted
}
