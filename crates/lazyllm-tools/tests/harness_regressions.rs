//! Regression tests for harness-level bugs found in the 2026-12-17 audit
//! (`docs/qa-reports/harness-level-2026-12-17.md`).

use std::sync::Arc;

use lazyllm_tools::handlers::file_write::FileWriteTool;
use lazyllm_tools::handlers::read_file::ReadFileTool;
use lazyllm_tools::handlers::shell_command::ShellCommandTool;
use lazyllm_tools::tool_executor::{ToolExecutor, ToolRequest};
use serde_json::json;

fn executor(root: &std::path::Path) -> ToolExecutor {
    let mut exec = ToolExecutor::new(root.to_path_buf());
    exec.register_tool(Arc::new(ReadFileTool));
    exec.register_tool(Arc::new(FileWriteTool));
    exec.register_tool(Arc::new(ShellCommandTool));
    exec
}

/// C4: aliases must be applied before required-field validation.
#[tokio::test]
async fn read_file_accepts_path_alias() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "hello").unwrap();
    let r = executor(dir.path())
        .execute_single("read_file", json!({"path": "a.txt"}), None)
        .await
        .unwrap();
    assert!(!r.is_error, "alias `path` should satisfy required `file`: {}", r.output);
    assert!(r.output.contains("hello"));
}

/// C3: write_file must not escape the root through a non-existent directory.
#[tokio::test]
async fn write_file_rejects_traversal_through_missing_dir() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir(&root).unwrap();
    let r = executor(&root)
        .execute_single(
            "write_file",
            json!({"path": "nope/../../escaped.txt", "content": "x"}),
            None,
        )
        .await
        .unwrap();
    assert!(r.is_error, "traversal should be rejected, got: {}", r.output);
    assert!(!dir.path().join("escaped.txt").exists(), "file escaped the project root");
}

/// C1 (executor side): parallel results come back in input order and go
/// through the same normalization/validation as `execute_single`.
#[tokio::test]
async fn execute_parallel_preserves_order_and_normalizes() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..8 {
        std::fs::write(dir.path().join(format!("f{i}.txt")), format!("value {i}")).unwrap();
    }
    let reqs: Vec<ToolRequest> = (0..8)
        .map(|i| ToolRequest {
            tool_name: "read_file".into(),
            // Mix canonical and aliased field names.
            input: if i % 2 == 0 { json!({"file": format!("f{i}.txt")}) } else { json!({"path": format!("f{i}.txt")}) },
        })
        .collect();
    let results = executor(dir.path()).execute_parallel(reqs, None).await;
    assert_eq!(results.len(), 8);
    for (i, (name, r)) in results.iter().enumerate() {
        assert_eq!(name, "read_file");
        assert!(!r.is_error, "f{i}: {}", r.output);
        assert!(r.output.contains(&format!("value {i}")), "result {i} out of order: {}", r.output);
    }
}

/// Scope enforcement used to be skipped entirely on the parallel path.
#[tokio::test]
async fn execute_parallel_enforces_allowed_tools() {
    let dir = tempfile::tempdir().unwrap();
    let allowed = vec![vec!["read_file".to_string()]];
    let results = executor(dir.path())
        .execute_parallel(
            vec![ToolRequest { tool_name: "shell_command".into(), input: json!({"command": "echo hi"}) }],
            Some(&allowed),
        )
        .await;
    assert!(results[0].1.is_error);
    assert!(results[0].1.output.contains("forbidden"), "{}", results[0].1.output);
}

/// A timed-out shell command must not survive, including `sh -c` grandchildren.
#[cfg(unix)]
#[tokio::test]
async fn shell_timeout_kills_process_group() {
    let dir = tempfile::tempdir().unwrap();
    let marker = "7.4321";
    let r = executor(dir.path())
        .execute_single(
            "shell_command",
            json!({"command": format!("sleep {marker} | cat"), "timeout_secs": 1}),
            None,
        )
        .await
        .unwrap();
    assert!(r.is_error && r.output.contains("timed out"), "{}", r.output);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let alive = std::process::Command::new("pgrep")
        .args(["-f", &format!("sleep {marker}")])
        .output()
        .unwrap();
    assert!(
        alive.stdout.is_empty(),
        "orphaned process still running: {}",
        String::from_utf8_lossy(&alive.stdout)
    );
}
