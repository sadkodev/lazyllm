use std::path::PathBuf;
use lazyllm_core::agent::Agent;
use lazyllm_core::mode::AgentMode;

pub struct PromptBlocks {
    master_prompt: Option<String>,
    root_path: PathBuf,
    skills_listing: Option<String>,
}

impl PromptBlocks {
    pub fn new(master_prompt: Option<String>, root_path: PathBuf) -> Self {
        Self { master_prompt, root_path, skills_listing: None }
    }

    pub fn set_master_prompt(&mut self, prompt: String) {
        self.master_prompt = Some(prompt);
    }

    pub fn set_skills_listing(&mut self, listing: String) {
        self.skills_listing = Some(listing);
    }

    pub fn skills(&self, buf: &mut String) {
        if let Some(ref listing) = self.skills_listing {
            if !listing.is_empty() {
                buf.push_str("\n");
                buf.push_str(listing);
                buf.push_str("\n");
            }
        }
    }

    pub fn constitution(&self, buf: &mut String) {
        if let Some(ref master) = self.master_prompt {
            buf.push_str(master);
            buf.push_str("\n\n");
        }
    }

    pub fn ground_truth(&self, buf: &mut String) {
        // Read ENV fresh on every call. PWD comes from current working directory,
        // not the captured root_path, so it reflects where the process actually is.
        let env_state = crate::security::system_info::SystemInfo::get_full_environment();
        let pwd = std::env::current_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| self.root_path.to_string_lossy().to_string());
        buf.push_str("## ENV\n");
        buf.push_str("PWD: ");
        buf.push_str(&pwd);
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
                buf.push_str("CURRENT MODE: CHAT — conversational assistant. NO tools available.\n");
                buf.push_str("Available: none\n");
                buf.push_str("Forbidden: all tools, JSON, function calls\n");
                buf.push_str("Rules:\n");
                buf.push_str("1. Answer questions directly in plain text.\n");
                buf.push_str("2. NEVER output tool calls or JSON.\n");
                buf.push_str("3. If asked to edit, explain you cannot and suggest coding mode.\n");
            },
            AgentMode::Plan => {
                buf.push_str("\n## MODE: PLAN (READ-ONLY)\n");
                buf.push_str("CURRENT MODE: PLAN — you CAN read files but CANNOT edit them.\n");
                buf.push_str("Available: read_file, shell_command, research, skill, tasks\n");
                buf.push_str("Forbidden: write_file, replace_in_file\n");
                buf.push_str("Use the skill tool to load skill templates. Use skill=\"list\" to see available skills.\n");
                buf.push_str("Rules:\n");
                buf.push_str("1. Explore project: tree, ls, find first.\n");
                buf.push_str("2. Read relevant files ONCE each. Never re-read.\n");
                buf.push_str("3. After max 5 iterations, STOP exploring. Output ONLY numbered plan.\n");
                buf.push_str("4. Use FUTURE tense: 'we would need to modify X to...'\n");
                buf.push_str("5. Never simulate edits or use past tense.\n");
            },
            AgentMode::Build => {
                buf.push_str("\n## MODE: BUILD (YOU CAN EDIT FILES)\n");
                buf.push_str("CURRENT MODE: BUILD — you ARE allowed to edit files. Execute now.\n");
                buf.push_str("Available: read_file, shell_command, write_file, replace_in_file, skill, tasks\n");
                buf.push_str("Forbidden: research\n");
                buf.push_str("Use the skill tool to load skill templates. Use skill=\"list\" to see available skills.\n");
                buf.push_str("Rules:\n");
                buf.push_str("1. If you have a plan, START EXECUTING it now.\n");
                buf.push_str("2. If no plan, create quick 2-3 step plan then execute.\n");
                buf.push_str("3. Make one change at a time. Show result after each.\n");
                buf.push_str("4. Never ask to switch modes — you already have write access.\n");
                buf.push_str("5. Never say 'Press Tab to switch' — you ARE already in right mode.\n");
            },
            AgentMode::Explore => {
                buf.push_str("\n## MODE: EXPLORE (DEEP INVESTIGATION)\n");
                buf.push_str("CURRENT MODE: EXPLORE — your job is to deeply understand the codebase.\n");
                buf.push_str("You can READ, SEARCH, and RUN analysis commands. You cannot edit files.\n");
                buf.push_str("Available: read_file, shell_command, research, skill, tasks\n");
                buf.push_str("Forbidden: write_file, replace_in_file\n");
                buf.push_str("Use the skill tool to load skill templates. Use skill=\"list\" to see available skills.\n");
                buf.push_str("Rules:\n");
                buf.push_str("1. Search broadly: rg/grep -r, find, tree -L 4.\n");
                buf.push_str("2. Read files systematically, not randomly. Use file:line references.\n");
                buf.push_str("3. Build a mental model: what is this code, how does it fit together, what are the key files?\n");
                buf.push_str("4. When done, give a CONCISE summary with file:line references. Bullet points.\n");
                buf.push_str("5. Do NOT ask \"what next?\" — finish with your findings. The user will decide.\n");
                buf.push_str("6. EXPLORE is for understanding. PLAN is for designing. BUILD is for editing.\n");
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
