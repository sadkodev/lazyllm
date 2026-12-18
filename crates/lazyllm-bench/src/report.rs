//! Aggregates runs into per-model metrics and renders the Markdown report.

use std::fmt::Write as _;

use serde::Serialize;

use crate::checks::CheckResult;
use crate::runner::RunOutcome;

#[derive(Debug, Clone, Serialize)]
pub struct TaskRun {
    pub model: String,
    pub tier: String,
    pub task: String,
    pub title: String,
    pub category: String,
    pub repeat: usize,
    pub passed: bool,
    pub checks: Vec<CheckResult>,
    pub outcome: RunOutcome,
    pub run_dir: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelSummary {
    pub model: String,
    pub tier: String,
    pub runs: usize,
    pub passed: usize,
    pub pass_rate: f64,
    pub checks_passed: usize,
    pub checks_total: usize,
    pub median_s: f64,
    pub median_ttft_s: Option<f64>,
    pub tool_calls: usize,
    pub tool_errors: usize,
    pub max_wave: usize,
    pub delegations: usize,
    pub empty_after_thinking: usize,
    pub loop_warnings: usize,
    pub timeouts: usize,
    pub output_tokens: u64,
    /// Share of request bytes repeated from the previous request (what the
    /// runtime can serve from its KV cache). Higher is faster.
    pub prompt_cached_pct: Option<f64>,
    /// Mean prompt processing time per model call (Ollama reports it; a
    /// cached prompt takes milliseconds).
    pub prompt_ms_per_call: Option<f64>,
    /// Share of prompt tokens the provider says it served from cache.
    pub provider_cached_pct: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub models: Vec<ModelSummary>,
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some(v[v.len() / 2])
}

impl Summary {
    #[must_use]
    pub fn build(models: &[String], runs: &[TaskRun]) -> Self {
        let models = models
            .iter()
            .map(|m| {
                let rs: Vec<&TaskRun> = runs.iter().filter(|r| &r.model == m).collect();
                let passed = rs.iter().filter(|r| r.passed).count();
                ModelSummary {
                    model: m.clone(),
                    tier: rs.first().map(|r| r.tier.clone()).unwrap_or_default(),
                    runs: rs.len(),
                    passed,
                    pass_rate: if rs.is_empty() { 0.0 } else { passed as f64 / rs.len() as f64 },
                    checks_passed: rs.iter().map(|r| r.checks.iter().filter(|c| c.passed).count()).sum(),
                    checks_total: rs.iter().map(|r| r.checks.len()).sum(),
                    median_s: median(rs.iter().map(|r| r.outcome.elapsed_ms as f64 / 1000.0).collect()).unwrap_or(0.0),
                    median_ttft_s: median(rs.iter().filter_map(|r| r.outcome.ttft_ms).map(|t| t as f64 / 1000.0).collect()),
                    tool_calls: rs.iter().map(|r| r.outcome.tools.len()).sum(),
                    tool_errors: rs.iter().map(|r| r.outcome.tool_errors()).sum(),
                    max_wave: rs.iter().map(|r| r.outcome.max_wave).max().unwrap_or(0),
                    delegations: rs.iter().map(|r| r.outcome.delegations).sum(),
                    empty_after_thinking: rs.iter().map(|r| r.outcome.empty_after_thinking).sum(),
                    loop_warnings: rs.iter().map(|r| r.outcome.loop_warnings).sum(),
                    timeouts: rs.iter().filter(|r| r.outcome.timed_out).count(),
                    output_tokens: rs.iter().map(|r| r.outcome.output_tokens).sum(),
                    prompt_cached_pct: {
                        let reused: u64 = rs.iter().map(|r| r.outcome.prompt_reused).sum();
                        let measured: u64 = rs.iter().map(|r| r.outcome.prompt_measured).sum();
                        (measured > 0).then(|| reused as f64 * 100.0 / measured as f64)
                    },
                    prompt_ms_per_call: {
                        let ms: u64 = rs.iter().map(|r| r.outcome.prompt_ms).sum();
                        let calls: u64 = rs.iter().map(|r| r.outcome.prompt_ms_calls).sum();
                        (calls > 0).then(|| ms as f64 / calls as f64)
                    },
                    provider_cached_pct: {
                        let cached: u64 = rs.iter().map(|r| r.outcome.cached_tokens).sum();
                        let total: u64 = rs.iter().map(|r| r.outcome.prompt_tokens).sum();
                        (cached > 0 && total > 0).then(|| cached as f64 * 100.0 / total as f64)
                    },
                }
            })
            .collect();
        Self { models }
    }
}

#[must_use]
pub fn summary_table(s: &Summary) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "| Model | Tier | Pass | Checks | Median time | Median TTFT | Prompt cached | Provider cached | Prompt ms/call | Tools (errors) | Max wave | Delegations | Timeouts |");
    let _ = writeln!(out, "|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    for m in &s.models {
        let _ = writeln!(
            out,
            "| `{}` | {} | {}/{} ({:.0}%) | {}/{} | {:.1}s | {} | {} | {} | {} | {} ({}) | {} | {} | {} |",
            m.model,
            m.tier,
            m.passed,
            m.runs,
            m.pass_rate * 100.0,
            m.checks_passed,
            m.checks_total,
            m.median_s,
            m.median_ttft_s.map_or("-".into(), |t| format!("{t:.1}s")),
            m.prompt_cached_pct.map_or("-".into(), |p| format!("{p:.0}%")),
            m.provider_cached_pct.map_or("-".into(), |p| format!("{p:.0}%")),
            m.prompt_ms_per_call.map_or("-".into(), |ms| format!("{ms:.0}")),
            m.tool_calls,
            m.tool_errors,
            m.max_wave,
            m.delegations,
            m.timeouts,
        );
    }
    out
}

#[must_use]
pub fn markdown(s: &Summary, runs: &[TaskRun]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# LazyLLM harness benchmark\n");
    let _ = writeln!(out, "Generated {}.\n", chrono::Local::now().format("%Y-%m-%d %H:%M"));
    let _ = writeln!(out, "## Summary\n\n{}", summary_table(s));

    let mut tasks: Vec<&str> = runs.iter().map(|r| r.task.as_str()).collect();
    tasks.dedup();
    let mut seen = std::collections::HashSet::new();
    tasks.retain(|t| seen.insert(*t));
    let _ = writeln!(out, "## Tasks\n");
    let _ = write!(out, "| Task |");
    for m in &s.models {
        let _ = write!(out, " `{}` |", m.model);
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "|---|{}", "---|".repeat(s.models.len()));
    for t in &tasks {
        let _ = write!(out, "| {t} |");
        for m in &s.models {
            let rs: Vec<&TaskRun> = runs.iter().filter(|r| r.task == *t && r.model == m.model).collect();
            if rs.is_empty() {
                let _ = write!(out, " n/a |");
                continue;
            }
            let p = rs.iter().filter(|r| r.passed).count();
            let secs = median(rs.iter().map(|r| r.outcome.elapsed_ms as f64 / 1000.0).collect()).unwrap_or(0.0);
            let mark = if p == rs.len() { "✅" } else if p == 0 { "❌" } else { "⚠️" };
            let _ = write!(out, " {mark} {p}/{} · {secs:.1}s |", rs.len());
        }
        let _ = writeln!(out);
    }

    let failures: Vec<&TaskRun> = runs.iter().filter(|r| !r.passed).collect();
    if !failures.is_empty() {
        let _ = writeln!(out, "\n## Failures\n");
        for r in failures {
            let _ = writeln!(out, "### `{}` · {} — {} (run {})\n", r.model, r.task, r.title, r.repeat);
            for c in r.checks.iter().filter(|c| !c.passed) {
                let _ = writeln!(out, "- ✗ {} — {}", c.label, c.detail);
            }
            if let Some(e) = &r.outcome.error {
                let _ = writeln!(out, "- error: {e}");
            }
            let tools: Vec<String> = r.outcome.tools.iter().map(|t| format!("{}{}", t.tool, if t.is_error { "✗" } else { "" })).collect();
            let _ = writeln!(out, "- tools: {}", if tools.is_empty() { "none".into() } else { tools.join(", ") });
            let answer: String = r.outcome.answer.chars().take(400).collect();
            let _ = writeln!(out, "- answer: {}", answer.replace('\n', " "));
            let _ = writeln!(out, "- artifacts: `{}`\n", r.run_dir);
        }
    }
    out
}
