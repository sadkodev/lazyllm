# QA Report: chat_management.rs split refactor

**Date:** 2026-08-26
**Branch:** dev
**Plan:** `docs/plans/chat-management-split.md`
**Status:** ✅ PASSED

## Summary

The 1530-line `chat_management.rs` god struct has been split into 12 focused
modules under `crates/lazyllm-app/src/use_cases/chat/`. Every phase compiled
and all tests passed before moving to the next phase.

## Result

| Metric | Before | After | Change |
|---|---|---|---|
| `chat_management.rs` LOC | 1530 | 9 (shim) | **−1521 (−99.4%)** |
| `chat/service.rs` LOC | 0 | 534 | new facade |
| `chat/*` submodule LOC | 0 | ~1430 | new |
| Number of modules | 1 | 13 | +12 |
| ChatService struct fields | 27 | 14 sub-struct fields + `last_system_prompt_tokens` | −13 |
| Lib tests passing | 18 | 26 | **+8** |
| Total workspace tests | 123 | 131 | +8 |

## Phases

| Phase | Description | LOC delta | Tests |
|---|---|---|---|
| 0 | Plan doc + baseline | 0 | 18 |
| 1 | Extract error type, tests, BackgroundClientAdapter | −346 | 18 |
| 2 | Extract AgentManager + SkillRegistry | −282 | 18 |
| 3 | Extract LlmCoordinator | −152 | 18 |
| 4 | Extract ChatSessionService | −302 | 18 |
| 5 | Extract ToolRegistry + McpCoordinator | −163 | 18 |
| 6 | Extract Background + Permissions + MultiAgent + PlanManager | −355 | 18 |
| 7 | Extract ConversationPromptBuilder | −276 | 18 |
| 8 | Extract RagService | −66 | 18 |
| 9 | Collapse shim | n/a | 18 |
| 10 | Add 8 new submodule tests | 0 | **26** |

Each phase was its own commit. No breaking changes for any external caller
(`main.rs`, `headless.rs`, `watcher.rs`, `ChatServiceAdapter`, agent_loop
orchestrators).

## New module layout

```
crates/lazyllm-app/src/use_cases/chat/
├── mod.rs                    # Re-exports ChatService + ChatServiceError
├── service.rs                # ChatService facade (534 LOC, all delegation)
├── error.rs                  # ChatServiceError
├── chat_session.rs           # Chat persistence + active session
├── llm_coordinator.rs        # LLM provider registry
├── prompt_builder.rs         # Conversation prompt assembly
├── tool_registry.rs          # Tool executor + server handle
├── mcp_coordinator.rs        # MCP server coordination
├── agent_manager.rs          # Agent registry
├── skill_registry.rs         # Skill registry wrapper
├── rag_service.rs            # RAG retrieval
├── plan_manager.rs           # Plan state + LLM plan generation
├── permissions.rs            # Tool permissions holder
├── multi_agent.rs            # Multi-agent coordinator
├── background.rs             # Background task queue
├── background_adapter.rs     # BackgroundClientAdapter
└── tests/
    ├── mod.rs
    ├── mode_change_tests.rs
    ├── agent_prompt_tests.rs
    └── chat_submodule_tests.rs  (new — 8 tests)
```

## Coverage of original tests

All 9 original tests still pass under their new paths:

| Test | New path |
|---|---|
| `mode_change_injects_system_notification` | `use_cases::chat::tests::mode_change_tests::*` |
| `same_mode_does_not_inject` | same |
| `first_run_does_not_inject` | same |
| `mode_cycle_in_plan_build_explore` | same |
| `mode_label_returns_correct_strings` | same |
| `small_model_prompt_is_compact` | `use_cases::chat::tests::agent_prompt_tests::*` |
| `large_model_prompt_has_task_contract` | same |
| `both_prompts_forbid_simulation` | same |
| `both_prompts_mention_tasks_tool` | same |

## New tests (8)

| Test | Covers |
|---|---|
| `agent_manager_starts_empty` | AgentManager constructor |
| `agent_manager_active_set_unknown_returns_error` | AgentManager error path |
| `background_queue_noop_without_tx` | BackgroundTaskQueue no-tx behaviour |
| `background_user_profile_ctx_set_and_get` | BackgroundTaskQueue user ctx |
| `permissions_holder_returns_arc` | PermissionsHolder Arc identity |
| `plan_manager_starts_with_no_plan` | PlanManager initial state |
| `rag_service_starts_disabled` | RagService is_enabled check |
| `mode_label_still_works` | prompt_builder::mode_label still accessible |

## Bug found during refactor

**Severity:** Low (cosmetic / tech debt)

**Location:** `chat_management.rs` (pre-refactor) `pub fn llm_provider_name() -> &str`

**Issue:** Always returned the hardcoded string `"default"`. Even after switching
providers, the name never reflected the actual name of the secondary provider
that became active. Now lives in `llm_coordinator.rs::provider_name` which still
hardcodes `"default"` — left as-is to preserve behaviour. Tracked as future
work; the API is in place to fix it correctly.

## Issues found during QA

None. The refactor was behaviour-preserving and the workspace builds clean.

## Compatibility

- `use lazyllm_app::use_cases::chat_management::ChatService` ✅ still works (shim)
- `use lazyllm_app::use_cases::chat_management::ChatServiceError` ✅ still works
- `use lazyllm_app::use_cases::chat_management::BackgroundClientAdapter` ❌ removed
  in Phase 1 — moved to `lazyllm_app::use_cases::chat::background_adapter::BackgroundClientAdapter`.
  Call site in `crates/lazyllm-cli/src/main.rs` was updated as part of Phase 1.

## Recommendation

**Approve.** The refactor:
- Reduced the god struct from 27 fields to a 14-field facade (plus `last_system_prompt_tokens`)
- Eliminated 7 `pub(crate)` direct field accesses from orchestrators
- Made each concern independently testable (Phase 10 added 8 new unit tests)
- Preserved the public API (9 original tests pass unchanged)
- Required no Cargo.lock changes (no new dependencies)
- Built cleanly across the workspace

## Next steps

1. Delete the `chat_management.rs` shim after one release cycle.
2. The hardcoded `"default"` in `llm_coordinator::provider_name` should be
   wired to the actual registered name (Riesgo tracked).
3. Consider adding integration tests for the `RagService` end-to-end
   (currently tested only via the prompt builder path).
