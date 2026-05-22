use std::path::PathBuf;
use lazyllm_core::agent::Agent;
use lazyllm_core::mode::AgentMode;

pub struct PromptBlocks {
    master_prompt: Option<String>,
    root_path: PathBuf,
}

impl PromptBlocks {
    pub fn new(master_prompt: Option<String>, root_path: PathBuf) -> Self {
        Self { master_prompt, root_path }
    }

    pub fn set_master_prompt(&mut self, prompt: String) {
        self.master_prompt = Some(prompt);
    }

    pub fn constitution(&self, buf: &mut String) {
        if let Some(ref master) = self.master_prompt {
            buf.push_str(master);
            buf.push_str("\n\n");
        }
    }

    pub fn ground_truth(&self, buf: &mut String) {
        let env_state = crate::security::system_info::SystemInfo::get_full_environment();
        buf.push_str("## ENV\n");
        buf.push_str("PWD: ");
        buf.push_str(&self.root_path.to_string_lossy());
        buf.push_str("\n");
        buf.push_str(&env_state);
        buf.push_str("\n\n");
    }

    pub fn agent_role(&self, buf: &mut String, active_agent: Option<&Agent>) {
        if let Some(agent) = active_agent {
            buf.push_str("\n## ROLE: ");
            buf.push_str(&agent.render_prompt());
            buf.push('\n');
        }
    }

    pub fn project_context(&self, buf: &mut String) {
        let context_path = self.root_path.join("CONTEXT.md");
        if let Ok(content) = std::fs::read_to_string(&context_path) {
            let trimmed = content.trim();
            if !trimmed.is_empty() {
                buf.push_str("## PROJECT CONTEXT
");
                buf.push_str(trimmed);
                buf.push_str("

");
            }
        }
    }

    pub fn mode(&self, buf: &mut String, mode: AgentMode) {
        match mode {
            AgentMode::None => {
                buf.push_str("\n## MODE: CHAT\n");
                buf.push_str("You are in CHAT mode — a pure conversational assistant.\n");
                buf.push_str("CRITICAL RULES:\n");
                buf.push_str("- You have NO tools, NO file access, NO shell access.\n");
                buf.push_str("- NEVER output tool calls, JSON, or function invocations.\n");
                buf.push_str("- Reply with plain text only.\n");
                buf.push_str("- Answer questions directly and naturally.\n");
                buf.push_str("- If asked to edit code or run commands, explain that CHAT mode cannot do that and suggest switching to BUILD mode.\n");
            },
            AgentMode::Plan => {
                buf.push_str("\n## MODE: PLAN (READ-ONLY)\n");
                buf.push_str("You are in PLAN mode — you CAN read and explore files but CANNOT edit them.\n\n");
                buf.push_str("Available tools (ONLY these): read_file, shell_command, research.\n");
                buf.push_str("You CANNOT use: write_file, replace_in_file, insert_lines, replace_lines.\n\n");
                buf.push_str("Rules:\n");
                buf.push_str("- Respond with a numbered PLAN of steps to take.\n");
                buf.push_str("- You MAY use read_file and shell_command to inspect the codebase and gather information.\n");
                buf.push_str("- Use FUTURE tense for any write/edit actions: we would need to modify..., the next step would be to create...\n");
                buf.push_str("- Never use past tense or fake completion markers for edits.\n");
                buf.push_str("- NEVER write or edit files — you are PLANNING, not executing changes.\n");
                buf.push_str("- Each step must mention specific files in backticks.\n");
                buf.push_str("- End with: Press Tab to switch to Build mode to execute this plan.\n");
            },
            AgentMode::Build => {
                buf.push_str("\n## MODE: BUILD\n");
                buf.push_str("Available tools (ONLY these): read_file, shell_command, write_file, replace_in_file, nvim_read_file, insert_lines, replace_lines, vim_command, diagnostics. You CANNOT use: research. NEVER invent tool names - use ONLY shell_command for all shell operations. Use read_file to read files instead of shell_command cat. If a task requires deep exploration first, say: \"Press Tab to switch to Explore mode.\"\n");
            },
            AgentMode::Explore => {
                buf.push_str("\n## MODE: EXPLORE\n");
                buf.push_str("Available tools (ONLY these): read_file, shell_command, research, nvim_read_file, diagnostics. You CANNOT use: write_file, replace_in_file, insert_lines, replace_lines, vim_command. NEVER edit or create files. NEVER invent tool names - use read_file to read files, shell_command for ls, grep, find, tree. If the user asks you to edit code, say: \"Press Tab to switch to Build mode.\"\n");
            },
        }
    }
}

pub fn compute_max_tokens(messages: &[lazyllm_core::llm::LlmMessage], context_limit: usize) -> u32 {
    let prompt_chars: usize = messages.iter().map(|m| m.content.len()).sum();
    let estimated_prompt_tokens = (prompt_chars as f32 / 4.0).ceil() as usize;
    let safety_margin = 500;
    let available = context_limit.saturating_sub(estimated_prompt_tokens + safety_margin);
    available.min(16384).max(512) as u32
}
