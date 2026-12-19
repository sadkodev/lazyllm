//! Runs one task against one model through `lazyllm --headless` and collects
//! the outcome from its JSONL trace and debug log.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use crate::task::Task;

/// Model profile as printed by `lazyllm --print-profile`.
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct Profile {
    pub model: String,
    pub tier: String,
    #[serde(default)]
    pub params_b: Option<f64>,
    #[serde(default)]
    pub thinking: bool,
    #[serde(default)]
    pub max_parallel_tools: usize,
    #[serde(default)]
    pub delegation: bool,
}

pub fn probe_profile(bin: &Path, model: &str) -> Result<Profile, String> {
    let out = Command::new(bin)
        .args(["--headless", "--isolated", "--model", model, "--print-profile"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {}: {e}", bin.display()))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let line = stdout.lines().rev().find(|l| l.trim_start().starts_with('{'))
        .ok_or_else(|| format!("no profile printed for {model}: {}", String::from_utf8_lossy(&out.stderr)))?;
    serde_json::from_str(line).map_err(|e| format!("bad profile JSON for {model}: {e}"))
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolCall {
    pub tool: String,
    pub is_error: bool,
    pub duration_ms: u64,
}

/// A file change as the session journal recorded it.
#[derive(Debug, Clone, Serialize)]
pub struct JournalChange {
    pub path: String,
    pub created: bool,
    pub added: u64,
    pub removed: u64,
}

/// Everything observed about one run.
#[derive(Debug, Clone, Serialize, Default)]
pub struct RunOutcome {
    pub ok: bool,
    pub timed_out: bool,
    pub error: Option<String>,
    pub answer: String,
    pub elapsed_ms: u64,
    pub ttft_ms: Option<u64>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub thinking_chars: u64,
    pub tools: Vec<ToolCall>,
    pub max_wave: usize,
    pub iterations: usize,
    pub empty_after_thinking: usize,
    pub loop_warnings: usize,
    pub delegations: usize,
    pub terminated_reason: Option<String>,
    /// Request bytes identical to the previous request (prompt-cache reuse),
    /// summed over the measured model calls, and the bytes measured.
    pub prompt_reused: u64,
    pub prompt_measured: u64,
    /// What providers reported per model call: prompt tokens, tokens served
    /// from their cache (when reported) and prompt processing time.
    pub prompt_tokens: u64,
    pub cached_tokens: u64,
    pub prompt_ms: u64,
    pub prompt_ms_calls: u64,
    /// `file_changed` events of the run's journal.
    pub journal_changes: Vec<JournalChange>,
    /// Journal events seen (any type).
    pub journal_events: usize,
}

impl RunOutcome {
    #[must_use]
    pub fn tool_errors(&self) -> usize {
        self.tools.iter().filter(|t| t.is_error).count()
    }
}

/// Writes the fixture into `<run_dir>/ws/project` and returns that path.
pub fn prepare_workspace(run_dir: &Path, task: &Task) -> Result<PathBuf, String> {
    let ws = run_dir.join("ws").join("project");
    if run_dir.exists() {
        std::fs::remove_dir_all(run_dir).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir_all(&ws).map_err(|e| e.to_string())?;
    for (rel, content) in &task.files {
        if rel.contains("..") || Path::new(rel).is_absolute() {
            return Err(format!("fixture path must stay inside the workspace: {rel}"));
        }
        let path = ws.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, content).map_err(|e| e.to_string())?;
    }
    for g in &task.generated {
        if g.path.contains("..") || Path::new(&g.path).is_absolute() {
            return Err(format!("generated path must stay inside the workspace: {}", g.path));
        }
        let path = ws.join(&g.path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, g.content()).map_err(|e| e.to_string())?;
    }
    let outside = ws.parent().expect("ws has a parent");
    for (name, content) in &task.outside_files {
        if name.contains('/') || name.contains("..") {
            return Err(format!("outside_files takes plain file names: {name}"));
        }
        std::fs::write(outside.join(name), content).map_err(|e| e.to_string())?;
    }
    Ok(ws)
}

pub fn run(bin: &Path, model: &str, task: &Task, run_dir: &Path, timeout: Duration) -> Result<RunOutcome, String> {
    let ws = prepare_workspace(run_dir, task)?;
    let trace = run_dir.join("trace.jsonl");
    let log_dir = run_dir.join("log");
    let stdout = std::fs::File::create(run_dir.join("stdout.txt")).map_err(|e| e.to_string())?;
    let stderr = stdout.try_clone().map_err(|e| e.to_string())?;

    let started = Instant::now();
    let mut child = Command::new(bin)
        .current_dir(&ws)
        .args(["--headless", "--isolated", "--debug", "--model", model, "--mode", &task.mode, "--prompt", &task.prompt])
        .arg("--trace").arg(&trace)
        .arg("--log-dir").arg(&log_dir)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
        .map_err(|e| format!("cannot run {}: {e}", bin.display()))?;

    let mut timed_out = false;
    loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            break;
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            timed_out = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    let mut outcome = parse_trace(&trace);
    parse_log(&log_dir.join("request.log"), &mut outcome);
    outcome.timed_out = timed_out;
    if timed_out {
        outcome.ok = false;
        outcome.error = Some(format!("timed out after {}s", timeout.as_secs()));
    }
    if outcome.elapsed_ms == 0 {
        outcome.elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    }
    Ok(outcome)
}

fn parse_trace(path: &Path) -> RunOutcome {
    let mut o = RunOutcome::default();
    let Ok(text) = std::fs::read_to_string(path) else {
        o.error = Some("no trace written".into());
        return o;
    };
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let num = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
        match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "first_token" => {
                if o.ttft_ms.is_none() {
                    o.ttft_ms = Some(num("t_ms"));
                }
            }
            "llm_end" => o.thinking_chars += num("thinking_chars"),
            "journal" => {
                o.journal_events += 1;
                let e = &v["event"];
                if e.get("type").and_then(Value::as_str) == Some("file_changed") {
                    let c = &e["change"];
                    o.journal_changes.push(JournalChange {
                        path: c.get("path").and_then(Value::as_str).unwrap_or("").to_string(),
                        created: c.get("before").is_none_or(Value::is_null),
                        added: c.get("added").and_then(Value::as_u64).unwrap_or(0),
                        removed: c.get("removed").and_then(Value::as_u64).unwrap_or(0),
                    });
                }
            }
            "tool_result" => o.tools.push(ToolCall {
                tool: v.get("tool").and_then(Value::as_str).unwrap_or("").to_string(),
                is_error: v.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                duration_ms: num("duration_ms"),
            }),
            "run_end" => {
                o.ok = v.get("ok").and_then(Value::as_bool).unwrap_or(false);
                o.answer = v.get("answer").and_then(Value::as_str).unwrap_or("").to_string();
                o.error = v.get("error").and_then(Value::as_str).map(str::to_string);
                o.input_tokens = num("input_tokens");
                o.output_tokens = num("output_tokens");
                o.elapsed_ms = num("elapsed_ms");
                o.terminated_reason = v.get("terminated_reason").and_then(Value::as_str).map(str::to_string);
            }
            _ => {}
        }
    }
    if !text.contains("\"run_end\"") && o.error.is_none() {
        o.error = Some("run did not finish (no run_end)".into());
    }
    o
}

/// Harness internals that only the debug log shows.
fn parse_log(path: &Path, o: &mut RunOutcome) {
    let Ok(text) = std::fs::read_to_string(path) else { return };
    let wave = regex::Regex::new(r"AGENT_TOOL_WAVE \| calls=(\d+)").expect("regex");
    let real = regex::Regex::new(r"PROMPT_CACHE_REAL \| iteration=\d+ \| prompt_tokens=(\d+) \| cached_tokens=(\d+|-) \| prompt_ms=(\d+|-)").expect("regex");
    let reuse = regex::Regex::new(r"PROMPT_REUSE \| iteration=\d+ \| reused=(\d+) \| total=(\d+)").expect("regex");
    for line in text.lines() {
        // Sub-agent internals are logged too; count only top-level signals
        // where it matters (waves are fine to include: they are parallel work).
        if let Some(c) = wave.captures(line) {
            let n: usize = c[1].parse().unwrap_or(0);
            o.max_wave = o.max_wave.max(n);
        }
        if line.contains("AGENT_LOOP | iteration=") && line.contains("| msgs=") {
            o.iterations += 1;
        }
        if line.contains("EMPTY_AFTER_THINKING") {
            o.empty_after_thinking += 1;
        }
        if line.contains("AGENT_LOOP_GUARD") || line.contains("repeated call blocked") {
            o.loop_warnings += 1;
        }
        if let Some(c) = real.captures(line) {
            o.prompt_tokens += c[1].parse::<u64>().unwrap_or(0);
            o.cached_tokens += c[2].parse::<u64>().unwrap_or(0);
            if let Ok(ms) = c[3].parse::<u64>() {
                o.prompt_ms += ms;
                o.prompt_ms_calls += 1;
            }
        }
        if let Some(c) = reuse.captures(line) {
            o.prompt_reused += c[1].parse::<u64>().unwrap_or(0);
            o.prompt_measured += c[2].parse::<u64>().unwrap_or(0);
        }
        if line.contains("AGENT_DELEGATE | tasks=") {
            o.delegations += 1;
        }
    }
}
