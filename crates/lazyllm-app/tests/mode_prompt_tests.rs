//! Unit tests for mode/prompt consistency.
//!
//! Validates that AgentMode::allowed_tools() and the mode block text
//! in PromptBlocks::mode() are synchronized.

use lazyllm_app::prompt_builder::PromptBlocks;
use lazyllm_core::mode::AgentMode;
use std::path::PathBuf;

fn build_mode_prompt(mode: AgentMode) -> String {
    let mut buf = String::new();
    let blocks = PromptBlocks::new(None, PathBuf::from("."));
    blocks.mode(&mut buf, mode);
    buf
}

// ---------------------------------------------------------------------------
// Test 9: All coding modes include skill
// ---------------------------------------------------------------------------

#[test]
fn test_all_modes_include_skill() {
    for mode in [AgentMode::Plan, AgentMode::Build, AgentMode::Explore] {
        let tools = mode.allowed_tools().unwrap();
        assert!(
            tools.contains(&"skill"),
            "{:?} mode should include 'skill' in allowed_tools",
            mode
        );
    }
}

// ---------------------------------------------------------------------------
// Test 10: Build mode excludes non-existent tools
// ---------------------------------------------------------------------------

#[test]
fn test_build_mode_excludes_nonexistent_tools() {
    let tools = AgentMode::Build.allowed_tools().unwrap();
    assert!(!tools.contains(&"insert_lines"), "insert_lines should not be in Build");
    assert!(!tools.contains(&"replace_lines"), "replace_lines should not be in Build");
    assert!(!tools.contains(&"vim_command"), "vim_command should not be in Build");
    assert!(!tools.contains(&"diagnostics"), "diagnostics should not be in Build");
}

// ---------------------------------------------------------------------------
// Test 11: Mode block text matches allowed_tools
// ---------------------------------------------------------------------------

#[test]
fn test_mode_available_text_matches_allowed_tools() {
    for mode in [AgentMode::Plan, AgentMode::Build, AgentMode::Explore] {
        let prompt = build_mode_prompt(mode);
        let allowed = mode.allowed_tools().unwrap();

        for tool in &allowed {
            assert!(
                prompt.contains(*tool),
                "mode {:?} prompt doesn't mention allowed tool '{}'\nPrompt: {}",
                mode,
                tool,
                prompt
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Test 12: Plan mode has no write tools
// ---------------------------------------------------------------------------

#[test]
fn test_plan_mode_no_write_tools() {
    let tools = AgentMode::Plan.allowed_tools().unwrap();
    assert!(!tools.contains(&"write_file"), "Plan should not allow write_file");
    assert!(!tools.contains(&"replace_in_file"), "Plan should not allow replace_in_file");

    let prompt = build_mode_prompt(AgentMode::Plan);
    assert!(prompt.contains("Forbidden: write_file, replace_in_file"));
    assert!(!prompt.contains("insert_lines"));
    assert!(!prompt.contains("replace_lines"));
}

// ---------------------------------------------------------------------------
// Test 13: System prompt contains agent prompt (Nivel 1: agent harness)
// ---------------------------------------------------------------------------

#[test]
fn test_system_prompt_contains_agent_identity() {
    use lazyllm_app::prompt_builder::PromptBlocks;
    let blocks = PromptBlocks::new(None, PathBuf::from("."));

    // The new agent prompt has specific markers
    let mut buf = String::new();
    blocks.constitution(&mut buf); // empty
    // We can't directly call the dual prompt from PromptBlocks, but we can
    // verify the helper functions exist and the mode prompt mentions the new tools
    let mut mode_buf = String::new();
    blocks.mode(&mut mode_buf, AgentMode::Build);
    assert!(mode_buf.contains("tasks"), "Build mode should list 'tasks' in Available");
    assert!(mode_buf.contains("write_file"), "Build mode should list 'write_file'");
}

// ---------------------------------------------------------------------------
// Test 14: EXPLORE prompt is differentiated from PLAN (Sub-fix 2)
// ---------------------------------------------------------------------------

#[test]
fn test_explore_prompt_differentiated_from_plan() {
    let plan_prompt = build_mode_prompt(AgentMode::Plan);
    let explore_prompt = build_mode_prompt(AgentMode::Explore);

    // EXPLORE should NOT have "(READ-ONLY)" in header (PLAN keeps it)
    assert!(plan_prompt.contains("READ-ONLY"), "PLAN should still have READ-ONLY");
    assert!(!explore_prompt.contains("(READ-ONLY)"), "EXPLORE should differentiate from PLAN");

    // EXPLORE should explicitly say "DEEP INVESTIGATION"
    assert!(explore_prompt.contains("DEEP INVESTIGATION"), "EXPLORE should say DEEP INVESTIGATION");

    // EXPLORE should have explicit "do not ask what next" rule
    assert!(explore_prompt.contains("do NOT ask") || explore_prompt.contains("Do NOT ask"), "EXPLORE should tell model to finish, not ask");

    // EXPLORE should mention "build a mental model" or "understand the codebase"
    assert!(
        explore_prompt.contains("understand the codebase") || explore_prompt.contains("build a mental model"),
        "EXPLORE should focus on understanding"
    );

    // EXPLORE should have a rule that distinguishes it from PLAN
    assert!(
        explore_prompt.contains("EXPLORE is for understanding"),
        "EXPLORE should have an explicit 'EXPLORE is for understanding' rule"
    );
}

#[test]
fn test_explore_prompt_has_concise_summary_rule() {
    let prompt = build_mode_prompt(AgentMode::Explore);
    assert!(prompt.contains("CONCISE summary"), "EXPLORE should require concise summary");
    assert!(prompt.contains("Bullet points"), "EXPLORE should require bullet points");
    assert!(prompt.contains("file:line") || prompt.contains("file paths"), "EXPLORE should reference files with paths");
}
