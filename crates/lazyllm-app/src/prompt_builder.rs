use std::path::PathBuf;
use lazyllm_core::agent::Agent;
use lazyllm_core::mode::AgentMode;

pub struct PromptBlocks {
    master_prompt: Option<String>,
    root_path: PathBuf,
    skills_listing: Option<String>,
    /// Built on first use and then fixed for the session (see `repo_map`).
    repo_map: std::sync::OnceLock<String>,
}

impl PromptBlocks {
    #[must_use]
    pub fn new(master_prompt: Option<String>, root_path: PathBuf) -> Self {
        Self { master_prompt, root_path, skills_listing: None, repo_map: std::sync::OnceLock::new() }
    }

    pub fn set_master_prompt(&mut self, prompt: String) {
        self.master_prompt = Some(prompt);
    }

    pub fn set_skills_listing(&mut self, listing: String) {
        self.skills_listing = Some(listing);
    }

    pub fn skills(&self, buf: &mut String) {
        if let Some(ref listing) = self.skills_listing
            && !listing.is_empty() {
                buf.push('\n');
                buf.push_str(listing);
                buf.push('\n');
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
        let pwd = std::env::current_dir().map_or_else(|_| self.root_path.to_string_lossy().to_string(), |p| p.to_string_lossy().to_string());
        buf.push_str("## ENV\n");
        buf.push_str("PWD: ");
        buf.push_str(&pwd);
        buf.push('\n');
        buf.push_str(&env_state);
        buf.push_str("\n\n");
    }

    /// The project's files and public symbols, so the model locates code
    /// without `tree`/`ls` calls. Built once (with the first `budget`) and
    /// reused unchanged: it is part of the cached system prompt.
    pub fn repo_map(&self, buf: &mut String, budget: usize) {
        let map = self.repo_map.get_or_init(|| crate::repo_map::build(&self.root_path, budget));
        if map.is_empty() {
            return;
        }
        buf.push_str("## REPO MAP\nFiles and public symbols when the session started (files created later are not listed). Use it to find code instead of running tree/ls/find; read_file to see it.\n");
        buf.push_str(map);
        buf.push('\n');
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
                buf.push_str("3. If the user asks a QUESTION, answer it directly from what you read.\n");
                buf.push_str("4. If the user asks for a CHANGE, do not make it: once you have read enough, output a numbered plan (Step 1, Step 2, ...) naming the exact files and edits.\n");
                buf.push_str("5. Use FUTURE tense for changes: 'we would need to modify X to...'. Never claim you changed anything.\n");
                buf.push_str("6. shell_command accepts read-only pipelines: chain with &&, |, ; and for/if loops (e.g. `git log -3 && git branch --show-current`). Batch related reads into one call. Output redirection (>), $(...) and build/run commands are refused.\n");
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

impl PromptBlocks {
    /// Short mode rules for small models: same constraints, fewer words.
    pub fn mode_compact(&self, buf: &mut String, mode: AgentMode) {
        let text = match mode {
            AgentMode::None => "## MODE: CHAT\nNo tools. Answer in plain text.\n",
            AgentMode::Plan => "## MODE: PLAN (READ-ONLY)\n\
                You can read files and run read-only commands (chaining with && and | is fine). You CANNOT change any file.\n\
                - Question → read what you need, then answer directly.\n\
                - Change request → do NOT make it. Reply with a numbered plan: Step 1, Step 2... with exact files.\n\
                - Never say you changed something.\n",
            AgentMode::Build => "## MODE: BUILD\nYou can edit files. Make the change now with write_file / replace_in_file, then check it.\n",
            AgentMode::Explore => "## MODE: EXPLORE (READ-ONLY)\nInvestigate with read_file and read-only commands. You cannot edit. Finish with a short summary citing file:line.\n",
        };
        buf.push('\n');
        buf.push_str(text);
    }
}

#[must_use]
pub fn compute_max_tokens(messages: &[lazyllm_core::llm::LlmMessage], context_limit: usize) -> u32 {
    let prompt_chars: usize = messages.iter().map(|m| m.content.len()).sum();
    let estimated_prompt_tokens = (prompt_chars as f32 / 4.0).ceil() as usize;
    let safety_margin = 500;
    let available = context_limit.saturating_sub(estimated_prompt_tokens + safety_margin);
    available.min(16384).max(512) as u32
}
