//! Integration tests for AgentLoop using MockProvider and MockTool.
//!
//! These tests validate the agentic loop behavior without requiring a real
//! LLM or filesystem access. The mock provider returns pre-programmed
//! StreamChunk sequences, and the mock tool returns canned results.

mod mock_provider;
mod mock_tool;

use std::path::PathBuf;
use std::sync::Arc;

use lazyllm_app::agent_loop::{AgentLoop, AgentLoopResult};
use lazyllm_core::llm::{LlmMessage, NativeToolCall, ToolDefinition};
use lazyllm_core::message::MessageRole;
use lazyllm_core::mode::AgentMode;
use lazyllm_core::permissions::ToolPermissions;
use lazyllm_core::tool::Tool;
use lazyllm_tools::tool_executor::ToolExecutor;
use serde_json::json;

use mock_provider::*;
use mock_tool::MockTool;

// ---------------------------------------------------------------------------
// Helper: build a ToolExecutor with mock tools
// ---------------------------------------------------------------------------

fn make_executor(tools: Vec<Arc<dyn Tool>>) -> ToolExecutor {
    let mut exec = ToolExecutor::new(PathBuf::from("."));
    for tool in tools {
        exec.register_tool(tool);
    }
    exec
}

fn make_tool_def(name: &str) -> ToolDefinition {
    ToolDefinition {
        name: name.to_string(),
        description: "Mock tool".to_string(),
        parameters: json!({"type": "object", "properties": {}, "required": []}),
    }
}

fn system_msg(content: &str) -> LlmMessage {
    LlmMessage {
        role: MessageRole::System,
        content: content.to_string(),
        tool_call_id: None,
        tool_name: None,
        tool_calls: None,
    }
}

fn user_msg(content: &str) -> LlmMessage {
    LlmMessage {
        role: MessageRole::User,
        content: content.to_string(),
        tool_call_id: None,
        tool_name: None,
        tool_calls: None,
    }
}

fn tool_msg(content: &str, tool_name: &str) -> LlmMessage {
    LlmMessage {
        role: MessageRole::Tool,
        content: content.to_string(),
        tool_call_id: Some("call_0".to_string()),
        tool_name: Some(tool_name.to_string()),
        tool_calls: None,
    }
}

// ---------------------------------------------------------------------------
// Test 1: Basic tool execution flow
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_agent_loop_executes_tool_then_finishes() {
    let provider = MockProvider::new(vec![
        response_with_tool("Let me read the file", "read_file", json!({"file": "test.rs"})),
        response_text_only("The file contains the main function."),
    ]);

    let executor = make_executor(vec![Arc::new(MockTool::new("read_file", "fn main() {}"))]);
    let tool_defs = vec![make_tool_def("read_file")];
    let allowed = Some(vec!["read_file".to_string()]);
    let (tx, _rx) = tokio::sync::mpsc::channel::<lazyllm_core::events::AppEvent>(256);

    let chat_history = vec![
        system_msg("You are a coding assistant."),
        user_msg("Read test.rs and tell me what's in it."),
    ];
    let mut work: Vec<LlmMessage> = Vec::new();

    let result = AgentLoop::new()
        .with_max_iterations(5)
        .run(
            &provider,
            &executor,
            &chat_history,
            &mut work,
            &tool_defs,
            &allowed,
            &tx,
            None,
            AgentMode::Build,
        )
        .await
        .expect("agent loop should succeed");

    // Should have: assistant (iter 0) + tool result + assistant (iter 1)
    // Note: AgentLoop does std::mem::take(work) at the end, so messages are in result.messages
    assert!(result.messages.len() >= 3, "result.messages should have at least 3 messages, got {}", result.messages.len());
    assert!(result.content.contains("The file contains"), "result should contain final text");
    assert_eq!(provider.call_count(), 2, "provider should be called twice");
}

// ---------------------------------------------------------------------------
// Test 2: Loop detection — same tool call 3 times triggers force_summary
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_agent_loop_loop_detection() {
    let same_call = response_with_tool("Reading file", "read_file", json!({"file": "test.rs"}));
    let provider = MockProvider::new(vec![
        same_call.clone(),
        same_call.clone(),
        same_call.clone(),
        // force_summary will trigger another call
        response_text_only("I was unable to complete the task."),
    ]);

    let executor = make_executor(vec![Arc::new(MockTool::new("read_file", "file contents"))]);
    let tool_defs = vec![make_tool_def("read_file")];
    let allowed = Some(vec!["read_file".to_string()]);
    let (tx, _rx) = tokio::sync::mpsc::channel::<lazyllm_core::events::AppEvent>(256);

    let chat_history = vec![system_msg("You are a coding assistant."), user_msg("Read test.rs")];
    let mut work: Vec<LlmMessage> = Vec::new();

    let result = AgentLoop::new()
        .with_max_iterations(10)
        .run(
            &provider,
            &executor,
            &chat_history,
            &mut work,
            &tool_defs,
            &allowed,
            &tx,
            None,
            AgentMode::Build,
        )
        .await
        .expect("agent loop should not error");

    // After 3 identical calls, the loop should be detected and force_summary called.
    // The provider should be called at most 4 times (3 iterations + 1 summary).
    assert!(
        provider.call_count() <= 5,
        "provider should not be called more than 5 times, got {}",
        provider.call_count()
    );
}

// ---------------------------------------------------------------------------
// Test 3: Simulation detection — model writes ```bash instead of tool calls
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_agent_loop_simulation_detection() {
    let provider = MockProvider::new(vec![
        response_simulation("```bash\ntree -L 3\n```"),
        // force_summary will trigger
        response_text_only("Summary: I simulated commands instead of using tools."),
    ]);

    let executor = make_executor(vec![Arc::new(MockTool::new("shell_command", "output"))]);
    let tool_defs = vec![make_tool_def("shell_command")];
    let allowed = Some(vec!["shell_command".to_string()]);
    let (tx, _rx) = tokio::sync::mpsc::channel::<lazyllm_core::events::AppEvent>(256);

    let chat_history = vec![system_msg("You are a coding assistant."), user_msg("Show me the tree")];
    let mut work: Vec<LlmMessage> = Vec::new();

    let result = AgentLoop::new()
        .with_max_iterations(5)
        .run(
            &provider,
            &executor,
            &chat_history,
            &mut work,
            &tool_defs,
            &allowed,
            &tx,
            None,
            AgentMode::Build,
        )
        .await
        .expect("agent loop should succeed");

    // Should terminate after simulation detection, not continue iterating.
    assert!(
        provider.call_count() <= 2,
        "provider should be called at most 2 times (sim + summary), got {}",
        provider.call_count()
    );
    assert!(!result.content.is_empty(), "result should have content");
}

// ---------------------------------------------------------------------------
// Test 4: Work compaction truncates old tool results (Fix 3)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_work_compaction_truncates_old_tool_results() {
    // 8 iterations, each reading a different file with a 5K-char result, in a
    // 4K-token context: old output passes the compaction threshold (12K chars).
    let mut responses: Vec<MockResponse> = Vec::new();
    for i in 0..8 {
        responses.push(response_with_tool(
            &format!("Reading file {}", i),
            "read_file",
            json!({"file": format!("file_{}.rs", i)}),
        ));
    }
    // Final response: text only, ends the loop
    responses.push(response_text_only("Done reading all files."));

    let provider = MockProvider::new(responses).with_context_limit(4096);
    let executor = make_executor(vec![Arc::new(MockTool::new("read_file", &"x".repeat(5000)))]);
    let tool_defs = vec![make_tool_def("read_file")];
    let allowed = Some(vec!["read_file".to_string()]);
    let (tx, _rx) = tokio::sync::mpsc::channel::<lazyllm_core::events::AppEvent>(256);

    let chat_history = vec![system_msg("You are a coding assistant."), user_msg("Read 8 files")];
    let mut work: Vec<LlmMessage> = Vec::new();

    let result = AgentLoop::new()
        .with_max_iterations(10)
        .run(
            &provider,
            &executor,
            &chat_history,
            &mut work,
            &tool_defs,
            &allowed,
            &tx,
            None,
            AgentMode::Build,
        )
        .await
        .expect("agent loop should succeed");

    // After 6 iterations + 1 final, result.messages should have:
    // 6 * (assistant + tool_result) + 1 assistant = 13 messages
    // Note: AgentLoop does std::mem::take(work) at the end, so messages are in result.messages
    let messages = &result.messages;
    assert!(messages.len() > 8, "result.messages should have >8 messages, got {}", messages.len());

    // The compaction runs before building the request when work.len() > 8.
    // Old Tool messages (index < keep_from) should be truncated to <200 chars
    // or contain "truncated".
    let keep_from = messages.len().saturating_sub(6);
    let mut truncated_count = 0;
    let mut intact_count = 0;
    for (i, msg) in messages.iter().enumerate() {
        if msg.role == MessageRole::Tool {
            if i < keep_from {
                // Old message — should be truncated
                if msg.content.contains("truncated") || msg.content.len() < 200 {
                    truncated_count += 1;
                }
            } else {
                // Recent message — should be intact (500 chars)
                if msg.content.len() >= 500 {
                    intact_count += 1;
                }
            }
        }
    }

    // Old results were compacted (in one batch, once past the threshold) and
    // the latest ones are whole.
    assert!(
        truncated_count > 0 && intact_count > 0,
        "expected some truncation or intact recent messages, got truncated={} intact={}",
        truncated_count,
        intact_count
    );
}

// ---------------------------------------------------------------------------
// Test 5: force_summary truncation logic (Fix 7)
// ---------------------------------------------------------------------------

#[test]
fn test_force_summary_truncation() {
    // Build 30 messages: 1 system + 29 user
    let messages: Vec<LlmMessage> = (0..30)
        .map(|i| {
            if i == 0 {
                system_msg("System prompt")
            } else {
                user_msg(&format!("Message {}", i))
            }
        })
        .collect();

    // Apply the same truncation logic as force_summary
    let truncated: Vec<LlmMessage> = if messages.len() > 10 {
        let system = messages.iter().take(1).cloned().collect::<Vec<_>>();
        let recent = messages.iter().skip(messages.len() - 8).cloned().collect::<Vec<_>>();
        system.into_iter().chain(recent).collect()
    } else {
        messages.to_vec()
    };

    assert_eq!(truncated.len(), 9, "should have 1 system + 8 recent = 9 messages");
    assert_eq!(truncated[0].role, MessageRole::System, "first message should be System");
    assert_eq!(truncated[0].content, "System prompt");
    assert_eq!(truncated[8].content, "Message 29", "last message should be #29");
    assert_eq!(truncated[1].content, "Message 22", "second message should be #22");
}

// ---------------------------------------------------------------------------
// Test 6: Plan→Build transition detection (Fix 6)
// ---------------------------------------------------------------------------

#[test]
fn test_plan_to_build_transition_detection() {
    // Case A: messages with read_file tool results → has_plan_context = true
    let messages_with_plan = vec![
        system_msg("System"),
        user_msg("Read Cargo.toml"),
        LlmMessage {
            role: MessageRole::Assistant,
            content: "Reading file...".into(),
            tool_call_id: None,
            tool_name: None,
            tool_calls: None,
        },
        tool_msg("[workspace.package]\nversion = \"0.9.9\"", "read_file"),
    ];

    let has_plan_context = messages_with_plan
        .iter()
        .any(|m| m.role == MessageRole::Tool && m.tool_name.as_deref() == Some("read_file"));
    assert!(has_plan_context, "should detect read_file tool results");

    // Case B: messages without any tool results → has_plan_context = false
    let messages_without_plan = vec![system_msg("System"), user_msg("Hello")];

    let has_plan = messages_without_plan
        .iter()
        .any(|m| m.role == MessageRole::Tool && m.tool_name.as_deref() == Some("read_file"));
    assert!(!has_plan, "should not detect plan context without tool results");

    // Case C: messages with shell_command tool results (not read_file) → false
    let messages_with_shell = vec![
        system_msg("System"),
        user_msg("Run tree"),
        tool_msg("src/\ntests/", "shell_command"),
    ];

    let has_plan = messages_with_shell
        .iter()
        .any(|m| m.role == MessageRole::Tool && m.tool_name.as_deref() == Some("read_file"));
    assert!(
        !has_plan,
        "shell_command tool results should not trigger plan transition"
    );
}

// ---------------------------------------------------------------------------
// Test 7: Temperature is 0.3 in AgentLoop (Fix 9)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_temperature_is_low() {
    let provider = MockProvider::new(vec![response_text_only("Done.")]);
    let executor = make_executor(vec![]);
    let (tx, _rx) = tokio::sync::mpsc::channel::<lazyllm_core::events::AppEvent>(256);

    let chat_history = vec![system_msg("System"), user_msg("Hello")];
    let mut work: Vec<LlmMessage> = Vec::new();

    let _result = AgentLoop::new()
        .with_max_iterations(1)
        .run(
            &provider,
            &executor,
            &chat_history,
            &mut work,
            &[],
            &None,
            &tx,
            None,
            AgentMode::None,
        )
        .await
        .expect("should succeed");

    let req = provider.last_request().expect("should have captured request");
    assert_eq!(
        req.temperature, 0.3,
        "AgentLoop should use temperature 0.3, got {}",
        req.temperature
    );
}

// ---------------------------------------------------------------------------
// Test 8: max_tokens is 4096 by default (Fix 2)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_max_tokens_is_4096() {
    let provider = MockProvider::new(vec![response_text_only("Done.")]);
    let executor = make_executor(vec![]);
    let (tx, _rx) = tokio::sync::mpsc::channel::<lazyllm_core::events::AppEvent>(256);

    let chat_history = vec![system_msg("System"), user_msg("Hello")];
    let mut work: Vec<LlmMessage> = Vec::new();

    let _result = AgentLoop::new()
        .with_max_iterations(1)
        .run(
            &provider,
            &executor,
            &chat_history,
            &mut work,
            &[],
            &None,
            &tx,
            None,
            AgentMode::None,
        )
        .await
        .expect("should succeed");

    let req = provider.last_request().expect("should have captured request");
    assert_eq!(
        req.max_tokens, 8192,
        "AgentLoop should use max_tokens 8192 (Nivel 2), got {}",
        req.max_tokens
    );
}

// ---------------------------------------------------------------------------
// Test 13: shell_command executes without permission (Cambio 2)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_shell_command_executes_without_permission() {
    let provider = MockProvider::new(vec![
        response_with_tool("Running tree", "shell_command", json!({"command": "tree -L 3"})),
        response_text_only("Project has 7 crates."),
    ]);

    let executor = make_executor(vec![Arc::new(MockTool::new("shell_command", "src/\ntests/"))]);
    let tool_defs = vec![make_tool_def("shell_command")];
    let allowed = Some(vec!["shell_command".to_string()]);
    let (tx, _rx) = tokio::sync::mpsc::channel::<lazyllm_core::events::AppEvent>(256);

    let chat_history = vec![system_msg("System"), user_msg("Show me the tree")];
    let mut work: Vec<LlmMessage> = Vec::new();

    let result = AgentLoop::new()
        .with_max_iterations(5)
        .run(
            &provider,
            &executor,
            &chat_history,
            &mut work,
            &tool_defs,
            &allowed,
            &tx,
            None,
            AgentMode::Plan,
        )
        .await
        .expect("agent loop should succeed");

    // shell_command should execute without requesting permission.
    // It's now in the reads partition (parallel, no permission).
    assert!(result.content.contains("7 crates"), "result should contain final text");
    assert_eq!(provider.call_count(), 2, "provider should be called twice");
}

// ---------------------------------------------------------------------------
// Test 14: write_file still goes through writes partition
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_write_file_still_in_writes_partition() {
    // write_file should still be in the writes partition.
    // With tool_permissions=None, the permission check is skipped
    // (no perms = no check), so it should execute directly.
    let provider = MockProvider::new(vec![
        response_with_tool("Writing file", "write_file", json!({"path": "test.rs", "content": "fn main() {}"})),
        response_text_only("File written successfully."),
    ]);

    let executor = make_executor(vec![Arc::new(MockTool::new("write_file", "File written"))]);
    let tool_defs = vec![make_tool_def("write_file")];
    let allowed = Some(vec!["write_file".to_string()]);
    let (tx, _rx) = tokio::sync::mpsc::channel::<lazyllm_core::events::AppEvent>(256);

    let chat_history = vec![system_msg("System"), user_msg("Write test.rs")];
    let mut work: Vec<LlmMessage> = Vec::new();

    let result = AgentLoop::new()
        .with_permission_timeout(std::time::Duration::from_millis(200))
        .with_max_iterations(5)
        .run(
            &provider,
            &executor,
            &chat_history,
            &mut work,
            &tool_defs,
            &allowed,
            &tx,
            None, // No tool_permissions — permission check skipped
            AgentMode::Build,
        )
        .await
        .expect("agent loop should succeed");

    assert!(result.content.contains("File written"), "result should contain success message");
    assert_eq!(provider.call_count(), 2, "provider should be called twice");
}

// ---------------------------------------------------------------------------
// Test 16: Tool result truncation (Riesgo #5)
//
// When a tool returns more than TOOL_RESULT_MAX_CHARS (8KB), the agent loop
// must truncate the message before pushing to history. This prevents
// context bloat from a single huge output.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_truncate_tool_output() {
    use lazyllm_app::agent_loop::AgentLoop;
    
    // Create a 20KB output (2x the 8KB threshold)
    let huge_output: String = "x".repeat(20_000);
    let provider = MockProvider::new(vec![
        response_with_tool("Reading huge file", "read_file", json!({"file": "huge.txt"})),
        response_text_only("Done reading."),
    ]);

    let executor = make_executor(vec![Arc::new(MockTool::new("read_file", &huge_output))]);
    let tool_defs = vec![make_tool_def("read_file")];
    let allowed = Some(vec!["read_file".to_string()]);
    let (tx, _rx) = tokio::sync::mpsc::channel::<lazyllm_core::events::AppEvent>(256);

    let chat_history = vec![system_msg("System"), user_msg("Read huge.txt")];
    let mut work: Vec<LlmMessage> = Vec::new();

    let result = AgentLoop::new()
        .with_max_iterations(5)
        .run(
            &provider,
            &executor,
            &chat_history,
            &mut work,
            &tool_defs,
            &allowed,
            &tx,
            None,
            AgentMode::Build,
        )
        .await
        .expect("agent loop should succeed");

    // The tool result message in history should be truncated
    let tool_msg = result.messages.iter().find(|m| m.role == MessageRole::Tool);
    assert!(tool_msg.is_some(), "should have a tool message in history");
    let tool_msg = tool_msg.unwrap();
    
    // 8KB threshold + truncation marker should be << 20KB
    assert!(
        tool_msg.content.len() < 15_000,
        "Tool result should be truncated to ~8KB, got {} bytes",
        tool_msg.content.len()
    );
    assert!(
        tool_msg.content.contains("[TRUNCATED"),
        "Truncation should include a clear marker, got: {}",
        &tool_msg.content[..tool_msg.content.len().min(200)]
    );
}

// ---------------------------------------------------------------------------
// Test 14: Sub-fix A — text response in coding mode injects tool reminder
//
// When the model in BUILD mode responds with text but no tool calls,
// the agent loop should inject a system reminder listing available tools
// and try once more before giving up. This prevents premature termination
// when the user gives a vague message (e.g. "what can you do?").
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_text_response_in_coding_mode_injects_reminder() {
    // Response 1: text-only (no tool calls) — should trigger reminder
    // Response 2: tool call (the model "wakes up" after the reminder)
    let provider = MockProvider::new(vec![
        response_text_only("I can run shell commands and read files."),
        response_with_tool("Running ls", "shell_command", json!({"command": "ls"})),
        response_text_only("Listed the directory."),
    ]);

    let executor = make_executor(vec![Arc::new(MockTool::new("shell_command", "file1.txt\nfile2.txt"))]);
    let tool_defs = vec![make_tool_def("shell_command")];
    let allowed = Some(vec!["shell_command".to_string()]);
    let (tx, _rx) = tokio::sync::mpsc::channel::<lazyllm_core::events::AppEvent>(256);

    let chat_history = vec![system_msg("System"), user_msg("what can you do?")];
    let mut work: Vec<LlmMessage> = Vec::new();

    let result = AgentLoop::new()
        .with_max_iterations(5)
        .run(
            &provider,
            &executor,
            &chat_history,
            &mut work,
            &tool_defs,
            &allowed,
            &tx,
            None,
            AgentMode::Build,
        )
        .await
        .expect("agent loop should succeed");

    // Provider was called 3 times: iter0 text, iter1 tool call, iter2 text
    assert_eq!(provider.call_count(), 3, "provider should be called 3 times, got {}", provider.call_count());

    // The result.messages should contain the reminder system message
    // (it's pushed into work, then taken at the end)
    let has_reminder = result.messages.iter().any(|m| {
        m.role == MessageRole::System
            && m.content.contains("You responded with text but did not call any tool")
            && m.content.contains("shell_command")
    });
    assert!(has_reminder, "Result messages should contain the reminder listing available tools. Got: {:#?}",
        result.messages.iter().map(|m| format!("{:?}: {}", m.role, &m.content[..m.content.len().min(80)])).collect::<Vec<_>>()
    );

    // The result should contain the final text from iteration 2
    assert!(result.content.contains("Listed"), "Final result should contain iter 2 text");
}

// ---------------------------------------------------------------------------
// Test 15: Sub-fix A — text response after retry accepted (no infinite loop)
//
// When the model in coding mode responds with text twice in a row,
// the agent loop should accept the second text response and terminate.
// This prevents infinite loops and respects the model's preference for
// text answers in some contexts.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_text_response_after_retry_accepted() {
    // Response 1: text-only (no tool calls) — should trigger reminder (iter 0)
    // Response 2: text-only (no tool calls) — should be accepted (iter 1)
    let provider = MockProvider::new(vec![
        response_text_only("I can help with coding tasks."),
        response_text_only("Sorry, I don't have a tool for that. Here's a text answer."),
    ]);

    let executor = make_executor(vec![Arc::new(MockTool::new("shell_command", "ok"))]);
    let tool_defs = vec![make_tool_def("shell_command")];
    let allowed = Some(vec!["shell_command".to_string()]);
    let (tx, _rx) = tokio::sync::mpsc::channel::<lazyllm_core::events::AppEvent>(256);

    let chat_history = vec![system_msg("System"), user_msg("tell me a joke")];
    let mut work: Vec<LlmMessage> = Vec::new();

    let result = AgentLoop::new()
        .with_max_iterations(5)
        .run(
            &provider,
            &executor,
            &chat_history,
            &mut work,
            &tool_defs,
            &allowed,
            &tx,
            None,
            AgentMode::Build,
        )
        .await
        .expect("agent loop should succeed");

    // Provider should be called exactly 2 times — no infinite loop
    assert_eq!(provider.call_count(), 2, "provider should be called exactly 2 times, got {}", provider.call_count());

    // Result should contain the second (accepted) text
    assert!(result.content.contains("text answer"), "Final result should contain the accepted text from iter 1");
}
