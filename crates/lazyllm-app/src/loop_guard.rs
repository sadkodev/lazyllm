use std::collections::VecDeque;

/// Semantic loop detection with multi-level guards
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
        Self::new(10, 0.92, 8)
    }

    /// Register a tool execution. Returns loop check result.
    pub fn register(
        &mut self,
        tool_name: &str,
        input: &str,
        output: &str,
        embedding: Option<Vec<f32>>,
    ) -> LoopCheck {
        self.current_depth += 1;

        // Check 1: Depth limit
        if self.current_depth > self.max_depth {
            return LoopCheck::DepthExceeded {
                depth: self.current_depth,
                max: self.max_depth,
            };
        }

        // Check 2: Exact input duplicate in recent history
        let input_hash = Self::hash_str(input);
        for record in self.history.iter().take(3) {
            if record.tool_name == tool_name && record.input_hash == input_hash {
                return LoopCheck::ExactDuplicate;
            }
        }

        // Check 3: Semantic similarity (if embedding available)
        if let Some(ref emb) = embedding {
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

        // Store record
        let record = ToolExecutionRecord {
            tool_name: tool_name.to_string(),
            input_hash,
            output_embedding: embedding,
            output_preview: output.chars().take(200).collect(),
        };
        if self.history.len() >= self.max_history {
            self.history.pop_back();
        }
        self.history.push_front(record);

        LoopCheck::Ok
    }

    pub fn reset_depth(&mut self) {
        self.current_depth = 0;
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
            LoopCheck::ExactDuplicate => "LOOP DETECTED: Exact duplicate tool execution detected. Provide final answer.".to_string(),
            LoopCheck::SemanticLoop { similarity, tool_name } => format!(
                "LOOP DETECTED: Semantic similarity {similarity:.2} for tool '{tool_name}'. Provide final answer."
            ),
            LoopCheck::DepthExceeded { depth, max } => format!(
                "LOOP DETECTED: Tool depth limit exceeded ({depth}/{max}). Provide final answer."
            ),
        }
    }
}
