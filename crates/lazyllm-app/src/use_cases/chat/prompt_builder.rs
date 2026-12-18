//! Conversation prompt assembly.
//!
//! Owns the `PromptBlocks` helper struct plus the master prompt string and
//! the assembly logic that turns a chat history into a list of `LlmMessages`
//! ready to be sent to the model.
//!
//! `build_conversation_messages` is the single entry point used by the
//! orchestrators. It produces:
//! 1. A system message (model-specific identity + constitution + ground truth
//!    + agent role + skills + mode + user-profile context).
//! 2. Optionally a [MODE CHANGED] notification if the chat was last used
//!    under a different `AgentMode`.
//! 3. The conversation history with deduplication and a per-tool-result
//!    budget to avoid blowing the context window.
//! 4. Optionally RAG-retrieved context appended to the system message.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use tracing::info;

use lazyllm_core::agent::Agent;
use lazyllm_core::chat::Chat;
use lazyllm_core::llm::LlmMessage;
use lazyllm_core::message::MessageRole;
use lazyllm_core::mode::AgentMode;
use lazyllm_core::text_utils;
 // unused but kept to match original imports

use crate::prompt_builder::PromptBlocks;
use crate::background::embedder::OllamaEmbedder;
use crate::background::retriever::RagRetriever;
use crate::use_cases::chat::error::ChatServiceError;

/// Human-readable label for an `AgentMode`, used in [MODE CHANGED] notifications.
#[must_use]
pub fn mode_label(mode: AgentMode) -> &'static str {
    match mode {
        AgentMode::None => "CHAT",
        AgentMode::Plan => "PLAN",
        AgentMode::Build => "BUILD",
        AgentMode::Explore => "EXPLORE",
    }
}

/// Dependencies needed to build a conversation prompt. Captured as a struct
/// so the builder stays decoupled from `ChatService` and can be unit-tested
/// with stub collaborators.
pub struct PromptBuilderDeps<'a> {
    pub model_name: &'a str,
    /// Tier from the model profile. Decides compact vs full prompt; falls back
    /// to a name/context heuristic when unknown.
    pub model_tier: Option<lazyllm_core::model_profile::ModelTier>,
    pub context_limit: usize,
    pub active_agent: Option<&'a Agent>,
    pub user_profile_ctx: Option<&'a str>,
    pub root_path: &'a PathBuf,
    pub rag_retriever: Option<&'a RagRetriever>,
    pub vector_store: Option<&'a std::sync::Arc<tokio::sync::Mutex<dyn lazyllm_storage::types::VectorStore>>>,
    pub embedder: &'a OllamaEmbedder,
}

/// Repo map size in the system prompt (~2.5K tokens with a large context,
/// ~500 otherwise).
const REPO_MAP_LARGE_CHARS: usize = 8_000;
const REPO_MAP_SMALL_CHARS: usize = 1_500;

/// System prompt of CHAT mode (no tools).
const CHAT_IDENTITY: &str = "# Identity\nYou are lazyllm, an assistant in the user's terminal.\n\n\
## MODE: CHAT\nNo tools are available in this mode: you cannot read or change files or run commands.\n\
- Answer directly and concisely, in Markdown.\n\
- Never write tool calls or JSON, and never pretend to have run something.\n\
- If the user wants files read or changed, say so and suggest switching mode (Tab): PLAN reads, BUILD edits.\n\n";

/// Maximum tool-result characters kept in context per message.
const TOOL_RESULT_MAX_PER_MSG: usize = 2_000;
/// Total tool-result budget across all history messages.
const TOOL_RESULT_BUDGET: usize = 10_000;
/// Minimum length for a tool result to be considered for dedup.
const DEDUP_MIN_LEN: usize = 100;

pub struct ConversationPromptBuilder {
    prompt_blocks: PromptBlocks,
    #[allow(dead_code)]
    master_prompt: Option<String>,
}

impl ConversationPromptBuilder {
    #[must_use]
    pub fn new(root_path: PathBuf) -> Self {
        Self {
            prompt_blocks: PromptBlocks::new(None, root_path),
            master_prompt: None,
        }
    }

    pub fn set_master_prompt(&mut self, prompt: String) {
        self.prompt_blocks.set_master_prompt(prompt);
    }

    pub fn set_skills_listing(&mut self, listing: String) {
        self.prompt_blocks.set_skills_listing(listing);
    }

    /// Build the full list of `LlmMessages` for the next prompt.
    pub async fn build(
        &self,
        chat: &Chat,
        agent_mode: AgentMode,
        deps: PromptBuilderDeps<'_>,
    ) -> Result<(Vec<LlmMessage>, usize), ChatServiceError> {
        let mut messages = Vec::new();
        let mut system_content = String::new();
        let model_name = deps.model_name.to_lowercase();
        let is_gemma4 = model_name.contains("gemma4") || model_name.contains("gemma-4");
        let context_limit = deps.context_limit;
        let is_small = match deps.model_tier {
            Some(tier) => tier == lazyllm_core::model_profile::ModelTier::Small,
            None => model_name.contains("4b") || model_name.contains("7b") || model_name.contains("8b")
                || (context_limit > 0 && context_limit <= 16384),
        };
        let max_history = if is_small { 6 } else { 16 };

        if is_gemma4 {
            system_content.push_str("<|think|>\n");
        }

        if agent_mode == AgentMode::None {
            // CHAT has no tools: the agent contract, tool discipline, ENV and
            // skills would be tokens the model pays for and cannot use.
            system_content.push_str(CHAT_IDENTITY);
            self.prompt_blocks.constitution(&mut system_content);
            if !is_small {
                self.prompt_blocks.project_context(&mut system_content);
            }
            self.prompt_blocks.agent_role(&mut system_content, deps.active_agent);
        } else if is_small {
            system_content.push_str(
                "# Identity\nYou are lazyllm-cli, an autonomous coding agent. You execute tasks end-to-end.\n\n\
                 # Rules\n- shell_command for ANY shell operation. Never write commands in ```bash blocks.\n\
                 - read_file for reading files. write_file / replace_in_file for editing.\n\
                 - Do NOT simulate. Do NOT ask permission for each step. Take initiative.\n\
                 - For multi-step tasks, call the tasks tool to track your plan.\n\n\
                 # Explore first\nls or tree -L 2 first. Never guess file paths; look before you search.\n\
                 Never search in dist/, build/, target/, node_modules/.\n\n\
                 # Output\nAnswer the question directly. After edits, end with 1-2 bullets: what changed.\n\n",
            );
            // Small models need the mode rules most: without them a read-only
            // PLAN turn tries to edit, and a question gets a plan.
            self.prompt_blocks.mode_compact(&mut system_content, agent_mode);
            let env_state = crate::security::system_info::SystemInfo::get_full_environment();
            let pwd = std::env::current_dir().map_or_else(|_| deps.root_path.to_string_lossy().to_string(), |p| p.to_string_lossy().to_string());
            system_content.push_str(&format!("\n## ENV\nPWD: {pwd}\n{env_state}\n"));
            // No repo map: small models get a deliberately compact prompt.
        } else {
            system_content.push_str(
                "# Identity\nYou are lazyllm, an autonomous coding agent. You execute tasks end-to-end without asking for confirmation at every step.\n\n\
                 # Task contract\nThe user gave you a task. Your job:\n\
                 1. Understand what they want (read code, search, ask only if truly unclear)\n\
                 2. Form a plan internally. For complex tasks (>3 steps), use the tasks tool to track it.\n\
                 3. Execute using tools.\n\
                 4. Verify your work (run the project's tests or checks, or re-read what you changed).\n\
                 5. Report what changed.\n\n\
                 You do NOT ask the user for permission at each step. You do NOT summarize prematurely. You do NOT stop at the first sign of progress -- verify and complete.\n\n\
                 # Tool discipline\n- shell_command for ANY shell operation. Never write commands in ```bash blocks or with $ prefix.\n\
                 - read_file for reading files. Never use cat/head/less via shell.\n\
                 - write_file / replace_in_file for edits.\n\
                 - Only call tools that are listed in your available tools. If a tool name is not in your tool list, it does NOT exist.\n\n\
                 # Explore First\nThe REPO MAP below lists the project's files and public symbols: locate code there instead of running tree/ls. Without a map, first run: tree -I 'node_modules|.git|dist|target' -L 3\n\
                 Never guess file locations: list the directory before reading a path you have not seen. Skip dist/, build/, target/.\n\n\
                 # Iteration\n- Take as many tool calls as needed. Don't artificially limit yourself.\n\
                 - If a tool fails, try a different approach. Don't repeat the same call 3 times.\n\
                 - If you've explored enough, take action. If you need to read more, read more.\n\
                 - For complex tasks, use the tasks tool to track sub-tasks. Mark them as you go.\n\n\
                 # Output\nWhen done, give a concise summary. Bullet points. What changed, where, why.\n\n",
            );
            self.prompt_blocks.constitution(&mut system_content);
            self.prompt_blocks.project_context(&mut system_content);
            if context_limit >= 8192 {
                self.prompt_blocks.ground_truth(&mut system_content);
            }
            let map_budget = if context_limit >= 32_768 { REPO_MAP_LARGE_CHARS } else { REPO_MAP_SMALL_CHARS };
            self.prompt_blocks.repo_map(&mut system_content, map_budget);
            self.prompt_blocks.agent_role(&mut system_content, deps.active_agent);
            self.prompt_blocks.skills(&mut system_content);
            self.prompt_blocks.mode(&mut system_content, agent_mode);
        }

        if let Some(profile_ctx) = deps.user_profile_ctx
            && !profile_ctx.is_empty() {
                system_content.push_str("\n## USER CONTEXT (learned from your work):\n");
                system_content.push_str(profile_ctx);
                system_content.push('\n');
            }

        let system_prompt_tokens = (system_content.len() as f32 / 4.0).ceil() as usize;
        let sys_len = system_content.len();

        messages.push(LlmMessage {
            role: MessageRole::System,
            content: system_content,
            tool_call_id: None,
            tool_name: None,
            tool_calls: None,
        });

        if let Some(prev_mode) = chat.last_mode()
            && prev_mode != agent_mode {
                let mode_change_msg = format!(
                    "[MODE CHANGED] The user has switched the agent mode from {} to {}. The system prompt above reflects the new mode. Previous messages in this conversation were generated under the old mode ({}) and may not follow current instructions. Respond according to the new mode's tools, persona, and rules from this point forward.",
                    mode_label(prev_mode),
                    mode_label(agent_mode),
                    mode_label(prev_mode),
                );
                messages.push(LlmMessage {
                    role: MessageRole::System,
                    content: mode_change_msg,
                    tool_call_id: None,
                    tool_name: None,
                    tool_calls: None,
                });
            }

        let history = chat.messages();
        // The window drops old messages in blocks of half its size, so its
        // start (right after the system prompt) stays put for several turns
        // and the runtime keeps serving the history from its KV cache. A
        // window that slid by one message per turn invalidated it every turn.
        let mut skip = window_start(history.len(), max_history);
        if skip > 0 {
            let trimmed = &history[skip..];
            if let Some(first) = trimmed.first()
                && first.role() == &MessageRole::Tool {
                    for j in (0..skip).rev() {
                        if history[j].role() == &MessageRole::Assistant {
                            skip = j;
                            break;
                        }
                    }
                }
        }
        let mut tool_budget_used: usize = 0;
        let history_slice = &history[skip..];

        let tool_msg_indices: Vec<usize> = history_slice
            .iter()
            .enumerate()
            .filter(|(_, m)| m.role() == &MessageRole::Tool)
            .map(|(i, _)| i)
            .collect();
        // A repeated tool result is replaced by a pointer to the first one.
        // Collapsing the later copy (not the earlier) leaves already-sent
        // messages untouched, which keeps the prompt prefix cacheable.
        let mut collapsed: HashSet<usize> = HashSet::new();
        {
            let mut seen: HashMap<&str, usize> = HashMap::new();
            for &idx in &tool_msg_indices {
                let content = history_slice[idx].content();
                if content.len() < DEDUP_MIN_LEN {
                    continue;
                }
                if seen.contains_key(content) {
                    collapsed.insert(idx);
                } else {
                    seen.insert(content, idx);
                }
            }
        }

        // Each message renders the same way whatever its distance from the
        // end, so a new turn only appends to the previous prompt.
        for (i, msg) in history_slice.iter().enumerate() {
            let content = match msg.role() {
                MessageRole::Tool => {
                    let raw = msg.content();
                    if collapsed.contains(&i) {
                        "[Same result as an earlier identical call above]".to_string()
                    } else if raw.len() > TOOL_RESULT_MAX_PER_MSG {
                        format!(
                            "{}\n[...truncated {} chars, use read_file to inspect]",
                            &raw[..raw.ceil_char_boundary(TOOL_RESULT_MAX_PER_MSG)],
                            raw.len().saturating_sub(TOOL_RESULT_MAX_PER_MSG)
                        )
                    } else {
                        raw.to_string()
                    }
                }
                MessageRole::Assistant => {
                    let raw = msg.content();
                    if raw.contains("<thinking>") {
                        text_utils::strip_thinking_blocks(raw).0
                    } else {
                        raw.to_string()
                    }
                }
                _ => msg.content().to_string(),
            };
            let final_content = if msg.role() == &MessageRole::Tool {
                let content_len = content.len();
                if tool_budget_used + content_len > TOOL_RESULT_BUDGET {
                    let remaining = TOOL_RESULT_BUDGET.saturating_sub(tool_budget_used);
                    if remaining > 200 {
                        format!(
                            "{}\n[...budget exceeded]",
                            &content[..content.ceil_char_boundary(remaining)]
                        )
                    } else {
                        "[Tool result omitted to save context]".to_string()
                    }
                } else {
                    tool_budget_used += content_len;
                    content
                }
            } else {
                content
            };
            messages.push(LlmMessage {
                role: msg.role().clone(),
                content: final_content,
                tool_call_id: msg.tool_call_id.clone(),
                tool_name: msg.tool_name.clone(),
                tool_calls: None,
            });
        }
        {
            let history_len: usize = history_slice.iter().map(|m| m.content().len()).sum();
            let total_prompt_chars = sys_len + history_len;
            info!(
                "PROMPT_BUDGET | sys={}chars/~{}tok | history={}msgs/{}chars | total={}chars | max_history={} | tool_budget={}/{} | dedup_collapsed={}",
                sys_len, system_prompt_tokens,
                history_slice.len(), history_len,
                total_prompt_chars,
                max_history,
                tool_budget_used, TOOL_RESULT_BUDGET,
                collapsed.len()
            );
        }

        // RAG retrieval
        if let (Some(retriever), Some(store)) = (deps.rag_retriever, deps.vector_store) {
            let recent_user: Vec<&str> = history
                .iter()
                .rev()
                .take(5)
                .filter(|m| m.role == MessageRole::User)
                .map(lazyllm_core::Message::content)
                .collect();
            if !recent_user.is_empty() {
                let query = recent_user.join(" ");
                match retriever.retrieve(&query, store, deps.embedder, 3).await {
                    Ok(results) if !results.is_empty() => {
                        tracing::info!("RAG_RETRIEVED | query_chars={} | hits={}", query.len(), results.len());
                        let mut rag_block = "\n## RELEVANT PAST CONTEXT (from previous conversations):\n".to_string();
                        for (i, r) in results.iter().take(3).enumerate() {
                            rag_block.push_str(&format!("{}) {}\n", i + 1, &r.text[..r.text.len().min(300)]));
                        }
                        // Its own message just before the user's question: in
                        // the system prompt it changed the very first message
                        // every turn, so nothing could be served from cache.
                        let rag_msg = LlmMessage {
                            role: MessageRole::System,
                            content: rag_block.trim_start().to_string(),
                            tool_call_id: None,
                            tool_name: None,
                            tool_calls: None,
                        };
                        let at = match messages.last() {
                            Some(last) if last.role == MessageRole::User => messages.len() - 1,
                            _ => messages.len(),
                        };
                        messages.insert(at, rag_msg);
                    }
                    Ok(_) => tracing::debug!("RAG_NO_HITS | query='{}'", &query[..query.len().min(40)]),
                    Err(e) => tracing::warn!("RAG_RETRIEVE_ERR | {}", e),
                }
            }
        }

        Ok((messages, system_prompt_tokens))
    }
}

/// First history message sent, for `len` messages and a window of `max`.
/// Over the limit, messages are dropped in blocks of `max / 2`: the window
/// holds between `max / 2` and `max` messages and its start only moves once
/// per block.
#[must_use]
pub fn window_start(len: usize, max: usize) -> usize {
    if len <= max || max == 0 {
        return 0;
    }
    let step = (max / 2).max(1);
    (len - max).div_ceil(step) * step
}

#[cfg(test)]
mod window_tests {
    use super::window_start;

    #[test]
    fn window_start_moves_in_blocks() {
        assert_eq!(window_start(10, 16), 0);
        assert_eq!(window_start(16, 16), 0);
        // 17..=24 messages: the same 8 dropped, start unchanged.
        let starts: Vec<usize> = (17..=24).map(|n| window_start(n, 16)).collect();
        assert!(starts.iter().all(|&s| s == 8), "{starts:?}");
        assert_eq!(window_start(25, 16), 16);
        for n in 17..200 {
            let kept = n - window_start(n, 16);
            assert!((8..=16).contains(&kept), "{n}: {kept}");
        }
    }
}
