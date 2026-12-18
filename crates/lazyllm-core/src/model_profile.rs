//! Model-aware harness policy.
//!
//! A [`ModelProfile`] describes what the active model is (size, capabilities)
//! and [`ModelProfile::policy`] turns that into a [`HarnessPolicy`]: how the
//! harness should drive it. Small local models get a lean, sequential,
//! no-thinking harness; frontier models get thinking, parallel tool execution
//! and sub-agent delegation.

use serde::{Deserialize, Serialize};

/// Coarse capability tier, derived from parameter count (or provider).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelTier {
    /// < 3B parameters. Thinking burns the whole budget; one tool at a time.
    Small,
    /// 3B – 30B parameters. Capable of tools and short reasoning.
    Medium,
    /// ≥ 30B parameters, cloud-hosted or frontier API models.
    Large,
}

impl std::fmt::Display for ModelTier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        })
    }
}

/// What the harness knows about the active model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelProfile {
    pub name: String,
    pub tier: ModelTier,
    /// Parameter count in billions, when known.
    pub params_b: Option<f64>,
    /// Model supports native tool calling.
    pub supports_tools: bool,
    /// Model supports a separate reasoning ("thinking") channel.
    pub supports_thinking: bool,
}

/// How the harness drives a model of a given profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HarnessPolicy {
    /// Ask the provider for a reasoning channel.
    pub thinking: bool,
    /// Max tool calls executed concurrently within one turn.
    pub max_parallel_tools: usize,
    /// Expose the `delegate` tool (parallel sub-agents).
    pub delegation: bool,
    /// Max sub-agents per `delegate` call.
    pub max_subagents: usize,
    /// Max size of one tool result in the model's context.
    pub tool_result_max_chars: usize,
    /// Model calls PLAN mode may spend exploring before it must answer.
    /// Small models wander; large ones need room to read a codebase.
    pub plan_explore_calls: usize,
}

const BILLION: f64 = 1_000_000_000.0;
const SMALL_MAX_B: f64 = 3.0;
const LARGE_MIN_B: f64 = 30.0;

impl ModelProfile {
    /// Profile from provider metadata (e.g. Ollama `/api/show`).
    ///
    /// `parameter_size` is the provider's string ("873.44M", "4.0B", "1T");
    /// `capabilities` lists flags such as `"tools"` and `"thinking"` (pass
    /// `None` when the provider does not report them).
    #[must_use]
    pub fn from_metadata(name: &str, parameter_size: Option<&str>, capabilities: Option<&[String]>) -> Self {
        let params_b = parameter_size
            .and_then(parse_parameter_size)
            .or_else(|| params_from_name(name));
        let tier = tier_for(name, params_b);
        let (supports_tools, supports_thinking) = match capabilities {
            Some(caps) => (
                caps.iter().any(|c| c == "tools"),
                caps.iter().any(|c| c == "thinking"),
            ),
            None => (true, name_suggests_thinking(name)),
        };
        Self { name: name.to_string(), tier, params_b, supports_tools, supports_thinking }
    }

    /// Profile from the model name alone (no provider metadata).
    #[must_use]
    pub fn from_name(name: &str) -> Self {
        Self::from_metadata(name, None, None)
    }

    /// A frontier API model (Gemini, OpenAI…): large, tools and thinking.
    #[must_use]
    pub fn frontier(name: &str) -> Self {
        Self {
            name: name.to_string(),
            tier: ModelTier::Large,
            params_b: None,
            supports_tools: true,
            supports_thinking: true,
        }
    }

    #[must_use]
    pub fn policy(&self) -> HarnessPolicy {
        match self.tier {
            ModelTier::Small => HarnessPolicy {
                thinking: false,
                max_parallel_tools: 1,
                delegation: false,
                max_subagents: 0,
                tool_result_max_chars: 4 * 1024,
                plan_explore_calls: 5,
            },
            ModelTier::Medium => HarnessPolicy {
                thinking: self.supports_thinking,
                max_parallel_tools: 4,
                delegation: false,
                max_subagents: 0,
                tool_result_max_chars: 8 * 1024,
                plan_explore_calls: 10,
            },
            ModelTier::Large => HarnessPolicy {
                thinking: self.supports_thinking,
                max_parallel_tools: 8,
                delegation: self.supports_tools,
                max_subagents: 4,
                tool_result_max_chars: 16 * 1024,
                plan_explore_calls: 16,
            },
        }
    }

    /// Short operating guidance for the model, appended to the system prompt.
    #[must_use]
    pub fn operating_hint(&self) -> &'static str {
        match self.tier {
            ModelTier::Small => {
                "## HOW TO WORK\nCall ONE tool at a time and wait for its result. Keep answers short and direct."
            }
            ModelTier::Medium => {
                "## HOW TO WORK\nTool calls you emit in the same turn run in parallel. When you need several independent reads or searches, request them together in one turn."
            }
            ModelTier::Large => {
                "## HOW TO WORK\nTool calls you emit in the same turn run in parallel (independent reads, searches and edits to different files). Batch independent calls into one turn instead of one per turn."
            }
        }
    }
}

fn tier_for(name: &str, params_b: Option<f64>) -> ModelTier {
    let lower = name.to_lowercase();
    if lower.contains("cloud") {
        return ModelTier::Large;
    }
    match params_b {
        Some(b) if b < SMALL_MAX_B => ModelTier::Small,
        Some(b) if b >= LARGE_MIN_B => ModelTier::Large,
        Some(_) => ModelTier::Medium,
        // Unknown local model: assume medium (safe middle ground).
        None => ModelTier::Medium,
    }
}

/// Parses "873.44M", "4.0B", "756b", "2.81T", "137M" into billions.
#[must_use]
pub fn parse_parameter_size(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let (num, unit) = s.split_at(s.find(|c: char| c.is_ascii_alphabetic())?);
    let value: f64 = num.trim().parse().ok()?;
    let scale = match unit.trim().to_ascii_uppercase().as_str() {
        "K" => 1e3,
        "M" => 1e6,
        "B" => BILLION,
        "T" => 1e12,
        _ => return None,
    };
    Some(value * scale / BILLION)
}

/// Extracts a size tag such as `:0.8b`, `-31b`, `_7B`, `:e2b` from a name.
fn params_from_name(name: &str) -> Option<f64> {
    let lower = name.to_lowercase();
    lower
        .split([':', '-', '_', '/'])
        .filter_map(|part| {
            let part = part.strip_prefix('e').unwrap_or(part);
            let digits = part.strip_suffix('b')?;
            let value: f64 = digits.parse().ok()?;
            (value > 0.0).then_some(value)
        })
        .next_back()
}

fn name_suggests_thinking(name: &str) -> bool {
    let lower = name.to_lowercase();
    ["qwen3", "deepseek-r1", "deepseek-v", "gpt-oss", "magistral", "glm", "kimi", "minimax"]
        .iter()
        .any(|k| lower.contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn parses_parameter_sizes() {
        assert!((parse_parameter_size("873.44M").unwrap() - 0.873_44).abs() < 1e-9);
        assert!((parse_parameter_size("4.0B").unwrap() - 4.0).abs() < 1e-9);
        assert!((parse_parameter_size("756b").unwrap() - 756.0).abs() < 1e-9);
        assert!((parse_parameter_size("2.81T").unwrap() - 2810.0).abs() < 1e-6);
        assert_eq!(parse_parameter_size(""), None);
        assert_eq!(parse_parameter_size("big"), None);
    }

    #[test]
    fn tiers_from_metadata() {
        let small = ModelProfile::from_metadata("qwen3.5:0.8b", Some("873.44M"), Some(&caps(&["tools", "thinking"])));
        assert_eq!(small.tier, ModelTier::Small);
        assert!(small.supports_thinking);
        assert!(!small.policy().thinking, "small models must not think");
        assert_eq!(small.policy().max_parallel_tools, 1);

        let medium = ModelProfile::from_metadata("qwen3:4b", Some("4.0B"), Some(&caps(&["tools", "thinking"])));
        assert_eq!(medium.tier, ModelTier::Medium);
        assert!(medium.policy().thinking);
        assert!(!medium.policy().delegation);

        let large = ModelProfile::from_metadata("kimi-k2.6:cloud", Some("1T"), Some(&caps(&["tools", "thinking"])));
        assert_eq!(large.tier, ModelTier::Large);
        assert!(large.policy().delegation);
        assert!(large.policy().max_parallel_tools > medium.policy().max_parallel_tools);
    }

    #[test]
    fn cloud_without_size_is_large() {
        let p = ModelProfile::from_metadata("minimax-m3:cloud", Some(""), None);
        assert_eq!(p.tier, ModelTier::Large);
    }

    #[test]
    fn thinking_requires_capability() {
        let p = ModelProfile::from_metadata("translategemma:4b", Some("4.3B"), Some(&caps(&["completion"])));
        assert!(!p.supports_thinking);
        assert!(!p.policy().thinking, "never request thinking from a model that lacks it");
        assert!(!p.supports_tools);
    }

    #[test]
    fn size_from_name_fallback() {
        assert_eq!(ModelProfile::from_name("qwen3.5:0.8b").tier, ModelTier::Small);
        assert_eq!(ModelProfile::from_name("nimble-v3:9b").tier, ModelTier::Medium);
        assert_eq!(ModelProfile::from_name("gemma4:31b-cloud").tier, ModelTier::Large);
        assert_eq!(ModelProfile::from_name("gemma4:e2b").tier, ModelTier::Small);
        assert_eq!(ModelProfile::from_name("mystery").tier, ModelTier::Medium);
    }
}
