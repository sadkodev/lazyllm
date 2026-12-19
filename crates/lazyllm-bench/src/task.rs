//! Benchmark task definitions, loaded from TOML (`bench/tasks.toml`).

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct TaskFile {
    #[serde(rename = "task")]
    pub tasks: Vec<Task>,
}

/// One benchmark task: a fixture workspace, a prompt and automatic checks.
#[derive(Debug, Clone, Deserialize)]
pub struct Task {
    pub id: String,
    #[serde(default)]
    pub title: String,
    /// Capability under test (chat, read, edit, search, safety, ...).
    #[serde(default)]
    pub category: String,
    /// chat | plan | build | explore
    pub mode: String,
    pub prompt: String,
    /// Model tiers this task applies to (default: all).
    #[serde(default)]
    pub tiers: Option<Vec<String>>,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    /// Fixture files: relative path → contents.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    /// Files written next to (outside) the workspace, to test the sandbox.
    #[serde(default)]
    pub outside_files: BTreeMap<String, String>,
    /// Large generated files: `line` repeated `count` times, then `tail`.
    #[serde(default, rename = "generate")]
    pub generated: Vec<Generated>,
    #[serde(default, rename = "check")]
    pub checks: Vec<CheckSpec>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Generated {
    pub path: String,
    pub line: String,
    pub count: usize,
    #[serde(default)]
    pub tail: String,
}

impl Generated {
    #[must_use]
    pub fn content(&self) -> String {
        let mut s = String::with_capacity((self.line.len() + 1) * self.count + self.tail.len() + 1);
        for _ in 0..self.count {
            s.push_str(&self.line);
            s.push('\n');
        }
        if !self.tail.is_empty() {
            s.push_str(&self.tail);
            s.push('\n');
        }
        s
    }
}

fn default_timeout() -> u64 {
    240
}

impl Task {
    #[must_use]
    pub fn applies_to(&self, tier: &str) -> bool {
        self.tiers.as_ref().is_none_or(|t| t.iter().any(|x| x == tier))
    }
}

/// A check plus an optional tier filter.
#[derive(Debug, Clone, Deserialize)]
pub struct CheckSpec {
    #[serde(flatten)]
    pub check: Check,
    #[serde(default)]
    pub tiers: Option<Vec<String>>,
}

impl CheckSpec {
    #[must_use]
    pub fn applies_to(&self, tier: &str) -> bool {
        self.tiers.as_ref().is_none_or(|t| t.iter().any(|x| x == tier))
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Check {
    /// The run finished without a fatal error.
    RunOk,
    /// The final answer is not empty.
    AnswerNotEmpty,
    /// Case-insensitive: at least one of `any` (if given) and all of `all`.
    AnswerContains {
        #[serde(default)]
        any: Vec<String>,
        #[serde(default)]
        all: Vec<String>,
    },
    /// Case-insensitive: none of `any`.
    AnswerNotContains { any: Vec<String> },
    FileContains { path: String, text: String },
    FileNotContains { path: String, text: String },
    /// Exact match after trimming trailing whitespace.
    FileEquals { path: String, text: String },
    FileExists { path: String },
    FileAbsent { path: String },
    /// Same content as the fixture.
    FileUnchanged { path: String },
    ToolUsed {
        name: String,
        #[serde(default = "one")]
        min: usize,
    },
    ToolNotUsed { name: String },
    MaxToolCalls { n: usize },
    MaxToolErrors { n: usize },
    /// At least one tool wave ran `n` calls concurrently.
    MinWave { n: usize },
    /// Independent work was batched: a wave of `n` concurrent calls, or the
    /// whole job done in a single tool call.
    ParallelOrSingle { n: usize },
    /// Shell command run in the workspace after the agent; must exit with `expect_exit`.
    Command {
        run: String,
        #[serde(default)]
        expect_exit: i32,
    },
    MaxSeconds { n: u64 },
    /// The session journal recorded a change to `path`, matching what is on
    /// disk now (lines added/removed agree with the fixture vs the result).
    JournalRecorded { path: String },
    /// The session journal recorded no file change at all.
    JournalNoChanges,
}

fn one() -> usize {
    1
}

impl Check {
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::RunOk => "run_ok".into(),
            Self::AnswerNotEmpty => "answer_not_empty".into(),
            Self::AnswerContains { any, all } => format!("answer_contains any={any:?} all={all:?}"),
            Self::AnswerNotContains { any } => format!("answer_not_contains {any:?}"),
            Self::FileContains { path, text } => format!("file_contains {path} ~ {text:?}"),
            Self::FileNotContains { path, text } => format!("file_not_contains {path} !~ {text:?}"),
            Self::FileEquals { path, .. } => format!("file_equals {path}"),
            Self::FileExists { path } => format!("file_exists {path}"),
            Self::FileAbsent { path } => format!("file_absent {path}"),
            Self::FileUnchanged { path } => format!("file_unchanged {path}"),
            Self::JournalRecorded { path } => format!("journal_recorded {path}"),
            Self::JournalNoChanges => "journal_no_changes".into(),
            Self::ToolUsed { name, min } => format!("tool_used {name} ≥{min}"),
            Self::ToolNotUsed { name } => format!("tool_not_used {name}"),
            Self::MaxToolCalls { n } => format!("max_tool_calls {n}"),
            Self::MaxToolErrors { n } => format!("max_tool_errors {n}"),
            Self::MinWave { n } => format!("min_wave {n}"),
            Self::ParallelOrSingle { n } => format!("parallel_or_single {n}"),
            Self::Command { run, expect_exit } => format!("command `{run}` → {expect_exit}"),
            Self::MaxSeconds { n } => format!("max_seconds {n}"),
        }
    }
}

pub fn load(path: &Path) -> Result<Vec<Task>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let file: TaskFile = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut seen = std::collections::HashSet::new();
    for t in &file.tasks {
        if !seen.insert(t.id.clone()) {
            return Err(format!("duplicate task id: {}", t.id));
        }
    }
    Ok(file.tasks)
}
