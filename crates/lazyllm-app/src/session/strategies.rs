use std::collections::HashMap;
use std::sync::RwLock;

use lazyllm_core::message::MessageRole;
use lazyllm_core::session::{CompactionResult, SessionContext, TokenCounter, TokenStrategy};



/// Model-aware token counter with per-model heuristic factors.
/// Replaces the hardcoded 4.0 chars/token heuristic.
pub struct AdaptiveTokenCounter {
    chars_per_token: RwLock<f32>,
}

impl AdaptiveTokenCounter {
    #[must_use]
    pub fn new() -> Self {
        Self {
            chars_per_token: RwLock::new(4.0),
        }
    }

    /// Update the heuristic factor based on model name substring matching.
    /// Falls back to 4.0 for unknown models.
    pub fn set_model(&self, model_name: &str) {
        let lower = model_name.to_lowercase();
        let factor = if lower.contains("gemma4") || lower.contains("gemma-4") {
            3.2
        } else if lower.contains("gemma3") || lower.contains("gemma-3") {
            3.2
        } else if lower.contains("qwen") {
            3.0
        } else if lower.contains("codellama") || lower.contains("code-llama") {
            2.8
        } else if lower.contains("llama3") || lower.contains("llama-3") {
            3.5
        } else if lower.contains("phi") || lower.contains("phi4") {
            3.3
        } else if lower.contains("mistral") {
            3.4
        } else if lower.contains("deepseek") {
            2.9
        } else if lower.contains("gemini") {
            3.5
        } else if lower.contains("gpt-4") || lower.contains("gpt4") {
            3.2
        } else {
            4.0
        };

        if let Ok(mut guard) = self.chars_per_token.write() {
            *guard = factor;
        }
    }

    pub fn current_factor(&self) -> f32 {
        match self.chars_per_token.read() {
            Ok(guard) => *guard,
            Err(_) => 4.0,
        }
    }
}

impl Default for AdaptiveTokenCounter {
    fn default() -> Self {
        Self::new()
    }
}

impl TokenCounter for AdaptiveTokenCounter {
    fn count(&self, text: &str) -> usize {
        let factor = self.current_factor();
        let chars = text.chars().count();
        (chars as f32 / factor).ceil() as usize
    }

    fn set_model(&self, model_name: &str) {
        AdaptiveTokenCounter::set_model(self, model_name);
    }

    fn count_messages(
        &self,
        messages: &[lazyllm_core::Message],
        system_prompt: Option<&str>,
    ) -> usize {
        let mut total = 0;
        if let Some(prompt) = system_prompt {
            total += self.count(prompt);
        }
        for msg in messages {
            total += self.count(msg.content());
            total += 4;
        }
        total
    }
}

pub struct SimpleTokenCounter {
    chars_per_token: f32,
}

impl SimpleTokenCounter {
    #[must_use]
    pub fn new() -> Self {
        Self {
            chars_per_token: 3.0,
        }
    }
}

impl Default for SimpleTokenCounter {
    fn default() -> Self {
        Self::new()
    }
}

impl TokenCounter for SimpleTokenCounter {
    fn count(&self, text: &str) -> usize {
        let chars = text.chars().count();
        (chars as f32 / self.chars_per_token).ceil() as usize
    }

    fn count_messages(
        &self,
        messages: &[lazyllm_core::Message],
        system_prompt: Option<&str>,
    ) -> usize {
        let mut total = 0;
        if let Some(prompt) = system_prompt {
            total += self.count(prompt);
        }
        for msg in messages {
            total += self.count(msg.content());
            total += 4;
        }
        total
    }
}

pub struct TruncateStrategy {
    preserve_system_prompt: bool,
    preserve_last_n_messages: usize,
}

impl TruncateStrategy {
    #[must_use]
    pub fn new() -> Self {
        Self {
            preserve_system_prompt: true,
            preserve_last_n_messages: 2,
        }
    }

    #[must_use]
    pub fn with_preserved_messages(n: usize) -> Self {
        Self {
            preserve_system_prompt: true,
            preserve_last_n_messages: n,
        }
    }
}

impl Default for TruncateStrategy {
    fn default() -> Self {
        Self::new()
    }
}

impl TokenStrategy for TruncateStrategy {
    fn name(&self) -> &'static str {
        "truncate"
    }

    fn compact(
        &self,
        context: &mut SessionContext,
        max_tokens: usize,
        token_counter: &dyn TokenCounter,
    ) -> CompactionResult {
        let original_tokens = context.token_count;
        let original_len = context.messages.len();

        if original_tokens <= max_tokens {
            return CompactionResult {
                original_tokens,
                compacted_tokens: original_tokens,
                messages_removed: 0,
                strategy_name: self.name(),
            };
        }

        let mut preserved_indices: Vec<usize> = Vec::new();

        if self.preserve_system_prompt
            && let Some(idx) = context
                .messages
                .iter()
                .position(|m| m.role() == &MessageRole::System)
            {
                preserved_indices.push(idx);
            }

        let last_n = context
            .messages
            .len()
            .saturating_sub(self.preserve_last_n_messages);
        preserved_indices.extend((last_n..context.messages.len()).rev());

        preserved_indices.sort_unstable();
        preserved_indices.dedup();

        let mut temp_context = SessionContext::new(context.session_id.clone());
        temp_context.system_prompt = context.system_prompt.clone();

        for (idx, msg) in context.messages.iter().enumerate() {
            if !preserved_indices.contains(&idx) {
                temp_context.messages.push(msg.clone());
            }
        }

        let system_text = temp_context.system_prompt.as_deref();
        let mut current_tokens = token_counter.count_messages(&temp_context.messages, system_text);

        while current_tokens > max_tokens && !temp_context.messages.is_empty() {
            temp_context.messages.remove(0);
            current_tokens = token_counter.count_messages(&temp_context.messages, system_text);
        }

        for preserved_idx in preserved_indices.iter().rev() {
            if *preserved_idx < context.messages.len() {
                temp_context
                    .messages
                    .insert(0, context.messages[*preserved_idx].clone());
            }
        }

        context.messages = temp_context.messages;
        context.token_count = token_counter.count_messages(&context.messages, system_text);
        context.compression_ratio = if original_tokens > 0 {
            context.token_count as f32 / original_tokens as f32
        } else {
            1.0
        };

        CompactionResult {
            original_tokens,
            compacted_tokens: context.token_count,
            messages_removed: original_len - context.messages.len(),
            strategy_name: self.name(),
        }
    }
}

pub struct RagCompactStrategy {
    preserve_system_prompt: bool,
    preserve_first_user: bool,
    importance_weights: HashMap<MessageRole, f32>,
}

struct ScoredMessage {
    index: usize,
    role: MessageRole,
    content: String,
    score: f32,
}

impl Default for RagCompactStrategy {
    fn default() -> Self {
        Self::new()
    }
}

impl RagCompactStrategy {
    #[must_use]
    pub fn new() -> Self {
        let mut weights = HashMap::new();
        weights.insert(MessageRole::User, 1.5);
        weights.insert(MessageRole::Assistant, 1.0);
        weights.insert(MessageRole::System, 2.0);

        Self {
            preserve_system_prompt: true,
            preserve_first_user: true,
            importance_weights: weights,
        }
    }
}

impl TokenStrategy for RagCompactStrategy {
    fn name(&self) -> &'static str {
        "rag_compact"
    }

    fn compact(
        &self,
        context: &mut SessionContext,
        max_tokens: usize,
        token_counter: &dyn TokenCounter,
    ) -> CompactionResult {
        let original_tokens = context.token_count;
        let original_len = context.messages.len();

        if original_tokens <= max_tokens {
            return CompactionResult {
                original_tokens,
                compacted_tokens: original_tokens,
                messages_removed: 0,
                strategy_name: self.name(),
            };
        }

        let mut scored: Vec<ScoredMessage> = context
            .messages
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let base_weight = self
                    .importance_weights
                    .get(m.role())
                    .copied()
                    .unwrap_or(1.0);
                let length_factor = 1.0 + (m.content().len() as f32 / 1000.0).min(1.0);
                let recency_factor = i as f32 / context.messages.len() as f32;

                let score = base_weight * length_factor * (0.5 + recency_factor * 0.5);

                ScoredMessage {
                    index: i,
                    role: m.role().clone(),
                    content: m.content().to_string(),
                    score,
                }
            })
            .collect();

        if self.preserve_first_user
            && let Some(pos) = scored.iter().position(|m| m.role == MessageRole::User) {
                scored[pos].score = f32::MAX;
            }

        if self.preserve_system_prompt
            && let Some(pos) = scored.iter().position(|m| m.role == MessageRole::System) {
                scored[pos].score = f32::MAX;
            }

        scored.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let mut selected_indices: Vec<usize> = Vec::new();
        let system_text = context.system_prompt.as_deref();

        for s in &scored {
            let msg_tokens = token_counter.count(&s.content) + 4;
            let projected_tokens: usize = selected_indices
                .iter()
                .map(|&idx| {
                    if idx < context.messages.len() {
                        token_counter.count(context.messages[idx].content()) + 4
                    } else {
                        0
                    }
                })
                .sum::<usize>()
                + msg_tokens;

            if projected_tokens <= max_tokens || selected_indices.len() < 2 {
                selected_indices.push(s.index);
            }
        }

        selected_indices.sort_unstable();
        let mut new_messages: Vec<lazyllm_core::Message> = Vec::new();
        for idx in &selected_indices {
            new_messages.push(context.messages[*idx].clone());
        }

        context.messages = new_messages;
        context.token_count = token_counter.count_messages(&context.messages, system_text);
        context.compression_ratio = if original_tokens > 0 {
            context.token_count as f32 / original_tokens as f32
        } else {
            1.0
        };

        CompactionResult {
            original_tokens,
            compacted_tokens: context.token_count,
            messages_removed: original_len - context.messages.len(),
            strategy_name: self.name(),
        }
    }
}

pub struct NoOpStrategy;

impl Default for NoOpStrategy {
    fn default() -> Self {
        Self
    }
}

impl TokenStrategy for NoOpStrategy {
    fn name(&self) -> &'static str {
        "noop"
    }

    fn compact(
        &self,
        _context: &mut SessionContext,
        _max_tokens: usize,
        _token_counter: &dyn TokenCounter,
    ) -> CompactionResult {
        CompactionResult {
            original_tokens: 0,
            compacted_tokens: 0,
            messages_removed: 0,
            strategy_name: self.name(),
        }
    }
}

/// Smart compression strategy that creates rule-based summaries of message pairs.
/// When context exceeds threshold, it compresses "middle" messages (preserving system + last 2).
/// Shows sync icon (`ICON_SYNC` = "󰄬") at 20% intervals during large model processing.
pub struct SummarizeStrategy {
    preserve_system_prompt: bool,
    preserve_last_n: usize,
    max_summary_chars: usize,
}

impl SummarizeStrategy {
    #[must_use]
    pub fn new() -> Self {
        Self {
            preserve_system_prompt: true,
            preserve_last_n: 2,
            max_summary_chars: 500,
        }
    }

    /// Compress a tool result to minimal format.
    fn compress_tool_result(content: &str) -> String {
        let lines: Vec<&str> = content.lines().collect();
        let tool_name = lines.first()
            .and_then(|l| l.strip_prefix("Tool Result ("))
            .and_then(|l| l.split(')').next())
            .unwrap_or("tool");
        let output_preview: String = lines.iter()
            .skip(1)
            .take(3)
            .copied()
            .collect::<Vec<&str>>()
            .join(" | ");
        let total_lines = lines.len();
        if total_lines > 5 {
            format!("[{tool_name}: {output_preview}... ({total_lines}L)]")
        } else {
            format!("[{tool_name}: {output_preview}]")
        }
    }

    /// Summarize a user-assistant pair into a compact context note.
    fn summarize_pair(user: &str, assistant: &str) -> String {
        let user_key = user.split('.').next().unwrap_or(user).chars().take(80).collect::<String>();
        let assistant_key = assistant.split('.').next().unwrap_or(assistant).chars().take(80).collect::<String>();
        format!("→{user_key} ⇒ {assistant_key}")
    }

    /// Check if a message is a tool result.
    fn is_tool_result(content: &str) -> bool {
        content.starts_with("Tool Result") || content.starts_with("```tool_result")
    }
}

impl Default for SummarizeStrategy {
    fn default() -> Self {
        Self::new()
    }
}

impl TokenStrategy for SummarizeStrategy {
    fn name(&self) -> &'static str {
        "summarize"
    }

    fn compact(
        &self,
        context: &mut SessionContext,
        max_tokens: usize,
        token_counter: &dyn TokenCounter,
    ) -> CompactionResult {
        let original_tokens = context.token_count;
        let original_len = context.messages.len();

        if original_tokens <= max_tokens {
            return CompactionResult {
                original_tokens,
                compacted_tokens: original_tokens,
                messages_removed: 0,
                strategy_name: self.name(),
            };
        }

        // Identify which messages to preserve vs compress
        let system_idx = if self.preserve_system_prompt {
            context.messages.iter().position(|m| m.role() == &MessageRole::System)
        } else {
            None
        };

        let last_n_cutoff = original_len.saturating_sub(self.preserve_last_n);

        let mut compressed = Vec::new();
        let mut i = 0;
        let mut pending_user: Option<String> = None;
        let mut skipped_count = 0;

        while i < context.messages.len() {
            let msg = &context.messages[i];
            let is_preserved = system_idx == Some(i) || i >= last_n_cutoff;

            if is_preserved {
                if let Some(user) = pending_user.take() {
                    compressed.push(lazyllm_core::Message::new(
                        MessageRole::System,
                        format!("[COMPACT] {user} (pair skipped during compact)"),
                    ));
                }
                compressed.push(msg.clone());
            } else if Self::is_tool_result(msg.content()) {
                let compressed_tool = Self::compress_tool_result(msg.content());
                compressed.push(lazyllm_core::Message::new(
                    MessageRole::System,
                    format!("[COMPACT] {compressed_tool}"),
                ));
                skipped_count += 1;
            } else if msg.role() == &MessageRole::User {
                if let Some(prev_user) = pending_user.take() {
                    compressed.push(lazyllm_core::Message::new(
                        MessageRole::System,
                        format!("[COMPACT] Asked: {}", prev_user.chars().take(60).collect::<String>()),
                    ));
                }
                pending_user = Some(msg.content().to_string());
                skipped_count += 1;
            } else if msg.role() == &MessageRole::Assistant {
                if let Some(user_text) = pending_user.take() {
                    let summary = Self::summarize_pair(
                        &user_text,
                        &msg.content().chars().take(self.max_summary_chars).collect::<String>()
                    );
                    compressed.push(lazyllm_core::Message::new(
                        MessageRole::System,
                        format!("[COMPACT] {summary}"),
                    ));
                } else {
                    compressed.push(lazyllm_core::Message::new(
                        MessageRole::System,
                        format!("[COMPACT] Response: {}", msg.content().chars().take(80).collect::<String>()),
                    ));
                }
                skipped_count += 1;
            } else {
                compressed.push(lazyllm_core::Message::new(
                    MessageRole::System,
                    format!("[COMPACT] {}", msg.content().chars().take(100).collect::<String>()),
                ));
                skipped_count += 1;
            }
            i += 1;
        }

        if let Some(user) = pending_user {
            compressed.push(lazyllm_core::Message::new(
                MessageRole::System,
                format!("[COMPACT] Asked: {}", user.chars().take(60).collect::<String>()),
            ));
        }

        context.messages = compressed;
        let system_text = context.system_prompt.as_deref();
        context.token_count = token_counter.count_messages(&context.messages, system_text);
        context.compression_ratio = if original_tokens > 0 {
            context.token_count as f32 / original_tokens as f32
        } else {
            1.0
        };

        CompactionResult {
            original_tokens,
            compacted_tokens: context.token_count,
            messages_removed: skipped_count,
            strategy_name: self.name(),
        }
    }
}
