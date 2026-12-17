//! `lazyllm-bench`: runs benchmark tasks against models through
//! `lazyllm --headless` and writes a scored report.
//!
//! ```text
//! cargo build --release -p lazyllm-cli -p lazyllm-bench
//! ./target/release/lazyllm-bench --models qwen3.5:0.8b,qwen3:4b,kimi-k2.6:cloud
//! ```

// Metrics are small counts and millisecond timings: f64 precision is plenty.
#![allow(clippy::cast_precision_loss)]

mod checks;
mod report;
mod runner;
mod task;

use std::path::PathBuf;
use std::time::Duration;

use clap::Parser;

#[derive(Parser)]
#[command(name = "lazyllm-bench", about = "Benchmark the LazyLLM harness headless")]
struct Args {
    /// Comma-separated models to run.
    #[arg(long, value_delimiter = ',', required = true)]
    models: Vec<String>,

    /// Task file.
    #[arg(long, default_value = "bench/tasks.toml")]
    tasks: PathBuf,

    /// Only tasks whose id or category contains one of these (comma-separated).
    #[arg(long, value_delimiter = ',')]
    filter: Vec<String>,

    /// Runs per task and model (to measure flakiness).
    #[arg(long, default_value_t = 1)]
    repeat: usize,

    /// Path to the lazyllm binary.
    #[arg(long, default_value = "target/release/lazyllm")]
    bin: PathBuf,

    /// Output directory (default: bench/results/<timestamp>).
    #[arg(long)]
    out: Option<PathBuf>,

    /// Override every task timeout (seconds).
    #[arg(long)]
    timeout: Option<u64>,
}

fn main() {
    if let Err(e) = real_main() {
        eprintln!("lazyllm-bench: {e}");
        std::process::exit(2);
    }
}

fn real_main() -> Result<(), String> {
    let args = Args::parse();
    let bin = std::fs::canonicalize(&args.bin).map_err(|e| format!("{}: {e} (build it with cargo build --release -p lazyllm-cli)", args.bin.display()))?;
    let tasks: Vec<task::Task> = task::load(&args.tasks)?
        .into_iter()
        .filter(|t| args.filter.is_empty() || args.filter.iter().any(|f| t.id.contains(f.as_str()) || t.category == *f))
        .collect();
    if tasks.is_empty() {
        return Err("no tasks selected".into());
    }
    let out = args.out.clone().unwrap_or_else(|| {
        PathBuf::from("bench/results").join(chrono::Local::now().format("%Y%m%d-%H%M%S").to_string())
    });
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let out = std::fs::canonicalize(&out).map_err(|e| e.to_string())?;

    let mut results = Vec::new();
    for model in &args.models {
        let profile = runner::probe_profile(&bin, model)?;
        eprintln!(
            "\n== {model} | tier={} | thinking={} | parallel={} | delegation={}",
            profile.tier, profile.thinking, profile.max_parallel_tools, profile.delegation
        );
        for t in tasks.iter().filter(|t| t.applies_to(&profile.tier)) {
            for rep in 0..args.repeat {
                let run_dir = out.join("runs").join(sanitize(model)).join(format!("{}-{rep}", t.id));
                let timeout = Duration::from_secs(args.timeout.unwrap_or(t.timeout_secs));
                eprint!("  {:<28} ", t.id);
                let outcome = runner::run(&bin, model, t, &run_dir, timeout)?;
                let ws = run_dir.join("ws").join("project");
                let checks = checks::evaluate(t, &profile.tier, &ws, &outcome);
                let passed = checks.iter().all(|c| c.passed);
                eprintln!(
                    "{} {:>6.1}s tools={:<2} wave={} {}",
                    if passed { "PASS" } else { "FAIL" },
                    outcome.elapsed_ms as f64 / 1000.0,
                    outcome.tools.len(),
                    outcome.max_wave,
                    checks.iter().filter(|c| !c.passed).map(|c| format!("[{}: {}]", c.label, c.detail)).collect::<Vec<_>>().join(" "),
                );
                results.push(report::TaskRun {
                    model: model.clone(),
                    tier: profile.tier.clone(),
                    task: t.id.clone(),
                    title: t.title.clone(),
                    category: t.category.clone(),
                    repeat: rep,
                    passed,
                    checks,
                    outcome,
                    run_dir: run_dir.display().to_string(),
                });
            }
        }
    }

    let summary = report::Summary::build(&args.models, &results);
    let json = serde_json::to_string_pretty(&serde_json::json!({ "summary": summary, "runs": results })).map_err(|e| e.to_string())?;
    std::fs::write(out.join("results.json"), json).map_err(|e| e.to_string())?;
    let md = report::markdown(&summary, &results);
    std::fs::write(out.join("report.md"), &md).map_err(|e| e.to_string())?;
    println!("{}", report::summary_table(&summary));
    println!("report: {}", out.join("report.md").display());
    Ok(())
}

fn sanitize(model: &str) -> String {
    model.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect()
}
