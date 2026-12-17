use std::collections::VecDeque;

/// Per-turn tool execution limit used by [`LoopGuard::default_config`].
/// `AgentLoop` caps iterations at 50 and each iteration may batch several
/// calls, so this is a hard ceiling against runaway turns, not a nudge.
pub const DEFAULT_MAX_TOOL_EXECUTIONS: u32 = 150;

/// Loop detection with multi-level guards. One instance covers one agent
/// run (one user turn): call [`LoopGuard::reset`] at the start of each run.
pub struct LoopGuard {
    history: VecDeque<ToolExecutionRecord>,
    max_history: usize,
    similarity_threshold: f32,
    max_depth: u32,
    current_depth: u32,
}

#[derive(Debug, Clone)]
struct ToolExecutionRecord {
    pub tool_name: String,
    pub input_hash: u64,
    pub output_hash: u64,
    pub output_embedding: Option<Vec<f32>>,
    #[allow(dead_code)]
    pub output_preview: String,
}

impl LoopGuard {
    #[must_use]
    pub fn new(max_history: usize, similarity_threshold: f32, max_depth: u32) -> Self {
        Self {
            history: VecDeque::with_capacity(max_history),
            max_history,
            similarity_threshold,
            max_depth,
            current_depth: 0,
        }
    }

    #[must_use]
    pub fn default_config() -> Self {
        Self::new(10, 0.92, DEFAULT_MAX_TOOL_EXECUTIONS)
    }

    /// Register a tool execution. Returns loop check result.
    ///
    /// The execution is always recorded, even when a loop is reported, so
    /// later checks see the full history.
    pub fn register(
        &mut self,
        tool_name: &str,
        input: &str,
        output: &str,
        embedding: Option<Vec<f32>>,
    ) -> LoopCheck {
        self.current_depth += 1;
        let input_hash = Self::hash_str(input);
        let output_hash = Self::hash_str(output);

        // Check 1: per-turn execution budget
        let check = if self.current_depth > self.max_depth {
            LoopCheck::DepthExceeded {
                depth: self.current_depth,
                max: self.max_depth,
            }
        // Check 2: same call AND same result as a recent one — no progress.
        // (Same input with a different output is legitimate, e.g. re-reading
        // a file after editing it.)
        } else if self.history.iter().take(3).any(|r| {
            r.tool_name == tool_name && r.input_hash == input_hash && r.output_hash == output_hash
        }) {
            LoopCheck::ExactDuplicate
        } else {
            self.semantic_check(tool_name, embedding.as_deref())
        };

        let record = ToolExecutionRecord {
            tool_name: tool_name.to_string(),
            input_hash,
            output_hash,
            output_embedding: embedding,
            output_preview: output.chars().take(200).collect(),
        };
        if self.history.len() >= self.max_history {
            self.history.pop_back();
        }
        self.history.push_front(record);

        check
    }

    fn semantic_check(&self, tool_name: &str, embedding: Option<&[f32]>) -> LoopCheck {

        // Check 3: Semantic similarity (only when an embedding is supplied)
        if let Some(emb) = embedding {
            for record in self.history.iter().take(5) {
                if let Some(rec_emb) = &record.output_embedding {
                    let sim = Self::cosine_similarity(emb, rec_emb);
                    if sim >= self.similarity_threshold {
                        return LoopCheck::SemanticLoop {
                            similarity: sim,
                            tool_name: tool_name.to_string(),
                        };
                    }
                }
            }
        }
        LoopCheck::Ok
    }

    pub fn reset_depth(&mut self) {
        self.current_depth = 0;
    }

    /// Start a new run: clears the execution budget and the history.
    pub fn reset(&mut self) {
        self.current_depth = 0;
        self.history.clear();
    }

    #[must_use]
    pub fn current_depth(&self) -> u32 {
        self.current_depth
    }

    fn hash_str(s: &str) -> u64 {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        s.hash(&mut hasher);
        hasher.finish()
    }

    fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
        let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
        let norm_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
        let norm_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm_a == 0.0 || norm_b == 0.0 {
            return 0.0;
        }
        dot / (norm_a * norm_b)
    }
}

#[derive(Debug, Clone)]
pub enum LoopCheck {
    Ok,
    ExactDuplicate,
    SemanticLoop { similarity: f32, tool_name: String },
    DepthExceeded { depth: u32, max: u32 },
}

impl LoopCheck {
    #[must_use]
    pub fn is_loop(&self) -> bool {
        !matches!(self, LoopCheck::Ok)
    }

    #[must_use]
    pub fn to_message(&self) -> String {
        match self {
            LoopCheck::Ok => String::new(),
            LoopCheck::ExactDuplicate => "LOOP WARNING: you just ran this exact tool call and got the exact same result. Use the result you already have or try a different approach; do not repeat it.".to_string(),
            LoopCheck::SemanticLoop { similarity, tool_name } => format!(
                "LOOP WARNING: the output of '{tool_name}' is {similarity:.2} similar to a recent one. You are not making progress; change approach or give your answer."
            ),
            LoopCheck::DepthExceeded { depth, max } => format!(
                "TOOL BUDGET EXHAUSTED: {depth} tool executions this turn (limit {max}). Stop calling tools and give your final answer now."
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinct_inputs_are_not_duplicates() {
        let mut g = LoopGuard::default_config();
        for i in 0..20 {
            let check = g.register("read_file", &format!("{{\"file\":\"f{i}\"}}"), "same output", None);
            assert!(!check.is_loop(), "call {i}: {check:?}");
        }
    }

    #[test]
    fn same_input_same_output_is_duplicate() {
        let mut g = LoopGuard::default_config();
        assert!(!g.register("read_file", "a", "out", None).is_loop());
        assert!(matches!(g.register("read_file", "a", "out", None), LoopCheck::ExactDuplicate));
    }

    #[test]
    fn same_input_new_output_is_progress() {
        // read → edit → re-read the same file is a normal workflow.
        let mut g = LoopGuard::default_config();
        assert!(!g.register("read_file", "a", "v1", None).is_loop());
        assert!(!g.register("write_file", "w", "ok", None).is_loop());
        assert!(!g.register("read_file", "a", "v2", None).is_loop());
    }

    #[test]
    fn budget_is_per_run_and_resets() {
        let mut g = LoopGuard::new(10, 0.92, 3);
        for i in 0..3 {
            assert!(!g.register("t", &i.to_string(), &i.to_string(), None).is_loop());
        }
        assert!(matches!(g.register("t", "x", "x", None), LoopCheck::DepthExceeded { .. }));
        g.reset();
        assert!(!g.register("t", "x", "x", None).is_loop());
    }

    #[test]
    fn default_budget_is_well_above_a_normal_turn() {
        // Regression: the old default (8) flagged every turn with >8 tool calls.
        let mut g = LoopGuard::default_config();
        for i in 0..50 {
            assert!(!g.register("t", &i.to_string(), &i.to_string(), None).is_loop());
        }
    }
}
