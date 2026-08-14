use async_trait::async_trait;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::RwLock;

use lazyllm_core::security::RiskLevel;
use lazyllm_core::skill::SkillRegistry;
use crate::tool_trait::{Tool, ToolResult};

pub struct SkillTool {
    registry: Arc<RwLock<SkillRegistry>>,
}

impl SkillTool {
    pub fn new(registry: Arc<RwLock<SkillRegistry>>) -> Self {
        Self { registry }
    }
}

#[async_trait]
impl Tool for SkillTool {
    fn name(&self) -> &str {
        "skill"
    }

    fn description(&self) -> &str {
        "Load a skill's full prompt template by name. Use skill=\"list\" to enumerate available skills. \
         The expanded skill prompt is returned for you to act on. Supports $ARGUMENTS placeholder substitution."
    }

    fn risk_level(&self) -> RiskLevel {
        RiskLevel::Safe
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "skill": {
                    "type": "string",
                    "description": "Skill name (without .md extension), or \"list\" to enumerate skills"
                },
                "args": {
                    "type": "string",
                    "description": "Arguments passed to the skill — replaces $ARGUMENTS in the template"
                }
            },
            "required": ["skill"]
        })
    }

    async fn execute(&self, input: Value, _root_path: &Path) -> ToolResult {
        let skill_name = input
            .get("skill")
            .and_then(|v| v.as_str())
            .map(String::from)
            .unwrap_or_default();

        if skill_name.is_empty() {
            return ToolResult::error(
                "ERROR: Missing 'skill' parameter. HINT: Provide a skill name, e.g. {\"skill\": \"rust-best-practices\"}",
            );
        }

        let args = input
            .get("args")
            .and_then(|v| v.as_str())
            .unwrap_or("");

        let registry = self.registry.read().await;

        if skill_name == "list" {
            let listing = registry.render_listing();
            if listing.is_empty() {
                return ToolResult::success(
                    "No skills found. Create SKILL.md files in .agents/skills/<name>/ to define skills.",
                );
            }
            return ToolResult::success(listing);
        }

        match registry.find(&skill_name) {
            Some(skill) => {
                let prompt = if args.is_empty() {
                    skill.template.replace("$ARGUMENTS", "")
                } else {
                    skill.template.replace("$ARGUMENTS", args)
                };
                let prompt = prompt.trim().to_string();
                if prompt.is_empty() {
                    return ToolResult::error(format!(
                        "Skill '{}' expanded to empty content.",
                        skill_name
                    ));
                }
                ToolResult::success(prompt)
            }
            None => ToolResult::error(format!(
                "Skill '{}' not found. Use skill=\"list\" to see available skills.",
                skill_name
            )),
        }
    }
}
