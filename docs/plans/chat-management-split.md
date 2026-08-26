# Plan: Split `chat_management.rs` (1530 LOC) into focused modules

**Status:** ACTIVE
**Created:** 2026-08-26
**Branch:** dev
**Goal:** Reduce `chat_management.rs` from a 27-field god struct to a thin facade
composing 12 focused modules under `crates/lazyllm-app/src/use_cases/chat/`.

## Diagnosis

`ChatService` is the #1 god node in the graph (47 edges, betweenness 0.110,
bridges Community 4 ↔ Community 23). The single 1530-line file mixes:

1. Chat persistence (`chats`, `active_chat_id`, `chat_repository`)
2. LLM provider registry (`llm_provider`, `secondary_providers`, `current_model`)
3. Tool registry (`tool_executor`, `tool_server`)
4. MCP coordination (`mcp_tool_names`, `mcp_configs`)
5. Agent registry (`agent_registry`, `active_agent`)
6. Skill registry (`skill_registry`, `prompt_blocks`)
7. RAG service (`rag_retriever`, `vector_store`, `embedder`)
8. Plan manager (`current_plan`, `plan()`, `execute_plan()`)
9. Permission holder (`tool_permissions`)
10. Multi-agent coordinator (`agent_router`, `pipeline_executor`)
11. Background task queue (`bg_tx`, `user_profile_ctx`)
12. Prompt assembly (`build_conversation_messages` — 278 LOC inline)

## Strategy

**Independent modules + shared `ServiceContext`.** Each responsibility moves to
its own `.rs` file with encapsulated state. `ChatService` becomes a thin facade
that holds a `ServiceContext` and delegates. External callers
(`ChatServiceAdapter`, `main.rs`, `watcher.rs`) keep the same API surface via
delegation methods.

## Target Layout

```
crates/lazyllm-app/src/use_cases/chat/
├── mod.rs                    # Re-exports
├── service.rs                # ChatService facade + ServiceContext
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
    ├── mode_change_tests.rs
    ├── agent_prompt_tests.rs
    └── prompt_builder_tests.rs (new)
```

## Phases

### Phase 0 — Preparation (NOW)
- Write this plan
- Capture baseline: `cargo test -p lazyllm-app` and `cargo clippy -p lazyllm-app`
- No code changes

### Phase 1 — Error + tests + BackgroundClientAdapter (zero-risk extraction)
- Move `ChatServiceError` → `chat/error.rs`
- Move `mode_change_tests` → `chat/tests/mode_change_tests.rs`
- Move `agent_prompt_tests` → `chat/tests/agent_prompt_tests.rs`
- Move `BackgroundClientAdapter` → `chat/background_adapter.rs`
- `chat_management.rs` keeps re-exports for backwards compat
- Tests still pass

### Phase 2 — AgentManager + SkillRegistry (read-mostly, easy)
- Extract agent state and skill state to their own modules
- `ChatService` holds `agents: AgentManager` + `skills: SkillRegistryWrapper`
- Public methods on `ChatService` delegate

### Phase 3 — LlmCoordinator
- Extract LLM provider state to `llm_coordinator.rs`

### Phase 4 — ChatSessionService + fix `pub(crate)` direct accesses
- Extract chat session state
- **REFACTOR FIRST**: `agent_loop_orchestrator.rs` and
  `chat_session_orchestrator.rs` access `svc.chats`, `svc.active_chat_id`,
  `svc.tool_executor`, `svc.llm_provider` directly via `pub(crate)`.
  Replace these with method calls BEFORE moving the fields.

### Phase 5 — ToolRegistry + McpCoordinator

### Phase 6 — Background + Permissions + MultiAgent + PlanManager

### Phase 7 — ConversationPromptBuilder (largest piece)
- 278-line `build_conversation_messages` becomes its own module
- Pass dependencies (model, agent, RAG service) as parameters or via ctx

### Phase 8 — RagService

### Phase 9 — Cleanup
- Collapse `chat_management.rs` shim → re-exports only
- Update `use_cases/mod.rs`

### Phase 10 — QA
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`
- E2E test: build a "todo-split-test" project via the agent
- Write QA report at `docs/qa-reports/chat-split-YYYY-MM-DD.md`

## Compatibility shim

`chat_management.rs` is kept as a 5-line re-export shim through Phase 9 so that
no external call site changes during the refactor. Removed in Phase 9.

## Done criteria

- `chat_management.rs` ≤ 20 LOC (or removed) ✅
- Each `chat/*.rs` has a single concern (verifiable by doc comment) ✅
- `ChatService` facade ≤ 250 LOC, zero business logic ✅
- All existing tests pass without modification ✅
- +15 new tests (1-2 per submodule) ✅
- `cargo clippy --workspace --all-targets -- -D warnings` clean ✅
- `cargo test --workspace` green ✅
- QA report written ✅
