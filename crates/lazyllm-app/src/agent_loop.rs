use futures::StreamExt;
use tokio::sync::mpsc;
use tracing::{info, warn};

use lazyllm_llm::provider::LlmProvider;
use crate::tool_executor::ToolExecutor;
use lazyllm_core::llm::{LlmError, LlmMessage, LlmRequest, NativeToolCall, ToolDefinition};
use lazyllm_core::message::MessageRole;
use lazyllm_core::security::RiskLevel;
use lazyllm_core::events::{AppEvent, PermissionResponse};
use lazyllm_core::mode::AgentMode;
use lazyllm_core::permissions::ToolPermissions;

const MAX_TOOL_ITERATIONS: usize = 10;
const TOOL_RESULT_MAX_CHARS: usize = 2000;
const MAX_IDENTICAL_CALLS: usize = 3;

pub struct AgentLoop {
    max_iterations: usize,
    max_tokens_per_iteration: u32,
}

impl AgentLoop {
    pub fn new() -> Self {
        Self { max_iterations: MAX_TOOL_ITERATIONS, max_tokens_per_iteration: 8192 }
    }

    pub fn with_max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens_per_iteration = max_tokens;
        self
    }

    pub fn with_max_iterations(mut self, max: usize) -> Self {
        self.max_iterations = max;
        self
    }

    fn truncate_tool_result(content: &str) -> String {
        if content.len() <= TOOL_RESULT_MAX_CHARS {
            content.to_string()
        } else {
            format!(
                "{}\n[...truncated {} chars]",
                &content[..content.ceil_char_boundary(TOOL_RESULT_MAX_CHARS)],
                content.len().saturating_sub(TOOL_RESULT_MAX_CHARS)
            )
        }
    }

    fn call_fingerprint(call: &NativeToolCall) -> String {
        let args_str = serde_json::to_string(&call.arguments).unwrap_or_default();
        let bound = args_str.ceil_char_boundary(200.min(args_str.len()));
        let short_args = &args_str[..bound];
        format!("{}:{}", call.name, short_args)
    }

    pub async fn run(
        &self,
        provider: &dyn LlmProvider,
        tool_executor: &ToolExecutor,
        messages: &mut Vec<LlmMessage>,
        tool_definitions: &[ToolDefinition],
        allowed_tools: &Option<Vec<String>>,
        event_tx: &mpsc::Sender<AppEvent>,
        tool_permissions: Option<std::sync::Arc<tokio::sync::Mutex<ToolPermissions>>>,
        agent_mode: AgentMode,
    ) -> Result<AgentLoopResult, LlmError> {

        let mut final_content = String::new();
        let mut total_input_tokens: u64 = 0;
        let mut total_output_tokens: u64 = 0;
        let mut call_history: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        let mut text_only_count: usize = 0; // iterations without real tool calls
        
        // File read cache: path -> (content, iteration_seen)
        // Prevents the model from re-reading the same file when it already has the full content
        let mut read_cache: std::collections::HashMap<String, String> = std::collections::HashMap::new();

        for iteration in 0..self.max_iterations {
            // Re-inject mode reminder every 3 iterations
            if iteration > 0 && iteration % 3 == 0 {
                let reminder = match agent_mode {
                    AgentMode::Build => "MODE REMINDER: You are in BUILD mode. You CAN edit files. Execute your plan now. Do not ask to switch modes.",
                    AgentMode::Plan => "MODE REMINDER: You are in PLAN mode. Read files, gather context, produce a numbered plan. Do NOT edit files.",
                    AgentMode::Explore => "MODE REMINDER: You are in EXPLORE mode. Search broadly, read files systematically, report findings.",
                    AgentMode::None => "MODE REMINDER: You are in CHAT mode. Answer directly without tools.",
                };
                messages.push(LlmMessage {
                    role: MessageRole::System,
                    content: reminder.to_string(),
                    tool_call_id: None, tool_name: None, tool_calls: None,
                });
            }

            let request = LlmRequest {
                messages: messages.clone(),
                max_tokens: self.max_tokens_per_iteration,
                temperature: 0.7,
                tools: if tool_definitions.is_empty() { None } else { Some(tool_definitions.to_vec()) },
                tool_choice: None,
            thinking: true,
            };

            info!("AGENT_LOOP | iteration={} | msgs={} | tools={}", iteration, messages.len(), tool_definitions.len());

            let stream = provider.generate_response_stream(&request).await?;

            let mut iteration_content = String::new();
            let mut iteration_tool_calls = Vec::new();
            let mut stream_error = false;

            let mut stream = Box::pin(stream);
            while let Some(chunk_result) = stream.next().await {
                match chunk_result {
                    Ok(chunk) => {
                        let chunk_content = chunk.content;
                        let chunk_tool_calls = chunk.tool_calls;
                        let chunk_input = chunk.input_tokens;
                        let chunk_output = chunk.output_tokens;

                        if !chunk_content.is_empty() {
                            iteration_content.push_str(&chunk_content);
                            let _ = event_tx.send(AppEvent::LlmResponseChunk(chunk_content)).await;
                        }
                        if !chunk_tool_calls.is_empty() {
                            iteration_tool_calls.extend(chunk_tool_calls);
                        }
                        if let Some(inp) = chunk_input {
                            total_input_tokens += inp;
                        }
                        if let Some(out) = chunk_output {
                            total_output_tokens += out;
                        }
                    }
                    Err(e) => {
                        warn!("AGENT_LOOP_STREAM_ERR | iteration={} | error={}", iteration, e);
                        stream_error = true;
                        break;
                    }
                }
            }

            if stream_error {
                if iteration_content.is_empty() {
                    return Err(LlmError::Provider("Stream error with no content received".to_string()));
                }
                final_content = iteration_content;
                break;
            }

            if !iteration_content.is_empty() {
                final_content = iteration_content.clone();
            }

            messages.push(LlmMessage {
                role: MessageRole::Assistant,
                content: iteration_content.clone(),
                tool_call_id: None,
                tool_name: None,
                tool_calls: if iteration_tool_calls.is_empty() { None } else { Some(iteration_tool_calls.clone()) },
            });

            if iteration_tool_calls.is_empty() {
                // Guardrail: detect text-based simulation of commands
                let simulates = iteration_content.contains("$ ")
                    || iteration_content.contains("```bash")
                    || iteration_content.contains("```sh")
                    || iteration_content.contains("```shell")
                    || (iteration_content.contains("```") && iteration_content.contains("tree"));
                
                if simulates {
                    text_only_count += 1;
                    warn!("AGENT_LOOP_SIMULATION | iter={} | count={} | model wrote pseudo-commands instead of tool calls", iteration, text_only_count);
                    
                    // Inject correction: force model to use real tools
                    // Force summary immediately — model is simulating, not using tools
                    info!("AGENT_LOOP | text simulation detected, forcing summary");
                    let inject = format!("STOP. You wrote {} chars of simulated shell commands instead of calling the shell_command tool. This is unacceptable — it produces fake output. Summarize what you found so far and wait for the user's next instruction.", iteration_content.len());
                    messages.push(LlmMessage {
                        role: MessageRole::System,
                        content: inject,
                        tool_call_id: None, tool_name: None, tool_calls: None,
                    });
                    match Self::force_summary(provider, messages, event_tx).await {
                        Ok(summary) => { final_content = summary; }
                        Err(_) => {}
                    }
                    break;
                } else {
                    info!("AGENT_LOOP | iteration={} | no tool_calls, done", iteration);
                    break;
                }

            } else {
                // Reset counter when model actually uses tools
                text_only_count = 0;
            }

            // Loop detection: record fingerprints FIRST, then check
            let mut loop_calls: Vec<usize> = Vec::new();
            for (idx, call) in iteration_tool_calls.iter().enumerate() {
                let fp = Self::call_fingerprint(call);
                let count = call_history.entry(fp).and_modify(|c| *c += 1).or_insert(1);
                if *count >= MAX_IDENTICAL_CALLS {
                    loop_calls.push(idx);
                }
            }
            
            // Check if ALL calls in this iteration are loop-detected
            let all_loops = loop_calls.len() == iteration_tool_calls.len() && !iteration_tool_calls.is_empty();
            
            if all_loops {
                info!("AGENT_LOOP | all calls loop-detected, forcing final response");
                match Self::force_summary(provider, messages, event_tx).await {
                    Ok(summary) => { final_content = summary; }
                    Err(_) => {
                        if final_content.trim().is_empty() {
                            final_content = "I was unable to complete the task due to repeated tool failures. Please try a different approach or rephrase your question.".to_string();
                        }
                    }
                }
                break;
            }
            
            // For individual loop calls, inject redirect messages
            for &idx in &loop_calls {
                let call = &iteration_tool_calls[idx];
                let fp = Self::call_fingerprint(call);
                let count = call_history.get(&fp).copied().unwrap_or(0);
                warn!("AGENT_LOOP | loop detected: {} called {} times, injecting redirect", call.name, count);
                messages.push(LlmMessage {
                    role: MessageRole::User,
                    content: format!("You called the tool '{}' {} times with the same arguments and it is not working. STOP calling that tool. Try a completely different approach or tell the user what you found so far. Do NOT repeat the same tool call.", call.name, count),
                    tool_call_id: None,
                    tool_name: None,
                    tool_calls: None,
                });
            }

            if all_loops {
                info!("AGENT_LOOP | all calls loop-detected, forcing final response");
                // Make one final LLM call without tools to get a summary
                match Self::force_summary(provider, messages, event_tx).await {
                    Ok(summary) => { final_content = summary; }
                    Err(_) => {
                        if final_content.trim().is_empty() {
                            final_content = "I was unable to complete the task due to repeated tool failures. Please try a different approach or rephrase your question.".to_string();
                        }
                    }
                }
                break;
            }

            info!("AGENT_LOOP | iteration={} | tool_calls={}", iteration, iteration_tool_calls.len());

            // Force plan output in PLAN mode after 3 exploration iterations
            if agent_mode == AgentMode::Plan && iteration >= 2 {
                let has_plan_output = iteration_content.contains("Step 1") 
                    || iteration_content.contains("step 1")
                    || iteration_content.contains("Plan:")
                    || iteration_content.contains("PLAN:");
                if !has_plan_output {
                    messages.push(LlmMessage {
                        role: MessageRole::System,
                        content: "PLAN MODE: You have explored enough. STOP making tool calls. Now output ONLY a numbered plan. List each step with the EXACT file to modify and what to change. Do NOT re-read files or run more commands.".to_string(),
                        tool_call_id: None, tool_name: None, tool_calls: None,
                    });
                    // Force summary now — break the loop, don't let the model keep exploring
                    info!("AGENT_LOOP | plan mode force-stop at iteration={}", iteration);
                    match Self::force_summary(provider, messages, event_tx).await {
                        Ok(summary) => { final_content = summary; }
                        Err(_) => {}
                    }
                    break;
                }
            }

            // Split into parallel-safe reads and sequential writes
            let (reads, others): (Vec<_>, Vec<_>) = iteration_tool_calls.iter()
                .partition(|c| c.name == "read_file" || c.name == "nvim_read_file");
            let ordered = if !reads.is_empty() && !others.is_empty() {
                // Execute reads first (parallel), then others (sequential)
                let mut all: Vec<&NativeToolCall> = Vec::new();
                all.extend(&reads);
                all.extend(&others);
                all
            } else {
                iteration_tool_calls.iter().collect()
            };
            let mut call_order = 0usize;

            for call in &ordered {
                // ── Permission check for Medium/High/Critical risk tools ──
                let tool_risk = tool_executor.find_tool(&call.name)
                    .map(|t| t.risk_level())
                    .unwrap_or(RiskLevel::High);

                let needs_permission = matches!(tool_risk, RiskLevel::Medium | RiskLevel::High | RiskLevel::Critical);

                if needs_permission {
                    // Check cached permissions first (also respects agent auto_approve)
                    let mut skip_permission = false;
                    let mut permission_allowed = false;
                    if let Some(ref perms) = tool_permissions {
                        let guard = perms.lock().await;
                        match guard.check(&call.name, &tool_risk) {
                            lazyllm_core::permissions::PermissionVerdict::Allow => {
                                skip_permission = true;
                                permission_allowed = true;
                            }
                            lazyllm_core::permissions::PermissionVerdict::Deny => {
                                skip_permission = true;
                                permission_allowed = false;
                            }
                            lazyllm_core::permissions::PermissionVerdict::Ask => {
                                skip_permission = false;
                            }
                        }
                    }

                    if !skip_permission {
                        // Ask user via TUI
                        let args_preview = serde_json::to_string(&call.arguments).unwrap_or_default();
                        let short_preview = if args_preview.len() > 120 {
                            format!("{}...", &args_preview[..args_preview.ceil_char_boundary(117)])
                        } else {
                            args_preview
                        };
                        let (tx, rx) = tokio::sync::oneshot::channel::<PermissionResponse>();
                        let _ = event_tx.send(AppEvent::RequestToolPermission {
                            tool_name: call.name.clone(),
                            args_preview: short_preview,
                            risk_level: tool_risk,
                            response_tx: tx,
                        }).await;

                        match rx.await {
                            Ok(response) => {
                                // Update cached permissions if "always" or "never"
                                if response.remember {
                                    if let Some(ref perms) = tool_permissions {
                                        let mut guard = perms.lock().await;
                                        if response.allowed {
                                            guard.allow_always(&call.name);
                                        } else {
                                            guard.deny_always(&call.name);
                                        }
                                    }
                                }
                                if !response.allowed {
                                    let _ = event_tx.send(AppEvent::AgentLoopToolResult {
                                        tool_name: call.name.clone(),
                                        output: "Tool execution denied by user.".to_string(),
                                        is_error: true,
                                        duration_ms: 0,
                                        diff: None,
                                    }).await;
                                    messages.push(LlmMessage {
                                        role: MessageRole::Tool,
                                        content: "Tool execution was denied by user. Do NOT retry the same tool call — adjust your approach or ask the user for guidance.".to_string(),
                                        tool_call_id: None,
                                        tool_name: Some(call.name.clone()),
                                        tool_calls: None,
                                    });
                                    continue;
                                }
                            }
                            Err(_) => {
                                // Channel dropped (TUI closed or similar), deny by default
                                let _ = event_tx.send(AppEvent::AgentLoopToolResult {
                                    tool_name: call.name.clone(),
                                    output: "Permission request cancelled.".to_string(),
                                    is_error: true,
                                    duration_ms: 0,
                                    diff: None,
                                }).await;
                                continue;
                            }
                        }
                    } else if !permission_allowed {
                        let _ = event_tx.send(AppEvent::AgentLoopToolResult {
                            tool_name: call.name.clone(),
                            output: "Tool execution blocked by permission policy.".to_string(),
                            is_error: true,
                            duration_ms: 0,
                            diff: None,
                        }).await;
                        messages.push(LlmMessage {
                            role: MessageRole::Tool,
                            content: "Tool execution was blocked by your permission policy. Do NOT retry the same tool call.".to_string(),
                            tool_call_id: None,
                            tool_name: Some(call.name.clone()),
                            tool_calls: None,
                        });
                        continue;
                    }
                }

                let _ = event_tx.send(AppEvent::SetToolActive(true)).await;
                let tool_start = std::time::Instant::now();

                // Check read cache to avoid re-reading files
                let is_read = call.name == "read_file" || call.name == "nvim_read_file";
                let file_key = if is_read {
                    let raw = call.arguments.get("file")
                        .or_else(|| call.arguments.get("path"))
                        .or_else(|| call.arguments.get("filepath"))
                        .or_else(|| call.arguments.get("filename"))
                        .and_then(|v| v.as_str()).unwrap_or("");
                    use std::path::PathBuf;
                    PathBuf::from(raw).canonicalize()
                        .unwrap_or_else(|_| PathBuf::from(raw))
                        .to_string_lossy()
                        .to_string()
                } else {
                    String::new()
                };
                
                if is_read && !file_key.is_empty() && read_cache.contains_key(&file_key) {
                    // Cache hit: return full content without re-executing
                    let cached = read_cache[&file_key].clone();
                    let _ = event_tx.send(AppEvent::AgentLoopToolResult {
                        tool_name: call.name.clone(),
                        output: Self::truncate_tool_result(&cached),
                        is_error: false,
                        duration_ms: 0,
                        diff: None,
                    }).await;
                    messages.push(LlmMessage {
                        role: MessageRole::Tool,
                        content: cached,
                        tool_call_id: None,
                        tool_name: Some(call.name.clone()),
                        tool_calls: None,
                    });
                    continue;
                }
                
                let allowed_list: Option<Vec<Vec<String>>> = allowed_tools.as_ref().map(|v| vec![v.clone()]);
                let result = tool_executor.execute_single(&call.name, call.arguments.clone(), allowed_list.as_deref()).await;
                let duration_ms = tool_start.elapsed().as_millis() as u64;
                
                // Dual-View Pattern: full output for agent, truncated for UI
                let full_output = result.as_ref().map(|r| r.output.clone()).unwrap_or_default();
                let (output, is_error) = match result {
                    Some(r) => (Self::truncate_tool_result(&r.output), r.is_error),
                    None => {
                        let available = tool_definitions.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", ");
                        let mode_info = match allowed_tools {
                            Some(tools) if !tools.is_empty() => format!(" ({} mode: only {} allowed)", 
                                if tools.contains(&"write_file".to_string()) { "Build" } else { "Explore" },
                                tools.join(", ")),
                            Some(_) => " (Plan mode: read-only tools)".to_string(),
                            None => String::new(),
                        };
                        let msg = format!("Tool '{}' is not available. Available tools: {}{}. Use shell_command for file operations.",
                            call.name, available, mode_info
                        );
                        (msg, true)
                    }
                };

                let _ = event_tx.send(AppEvent::SetToolActive(false)).await;

                // Auto-generate git diff for write/replace operations
                let diff = if (call.name == "write_file" || call.name == "replace_in_file") && !is_error {
                    if let Some(path_val) = call.arguments.get("path").or_else(|| call.arguments.get("file")) {
                        if let Some(path_str) = path_val.as_str() {
                            use std::process::Command;
                            Command::new("git")
                                .args(["diff", "--no-color", "--", path_str])
                                .output()
                                .ok()
                                .and_then(|o| {
                                    let diff_text = String::from_utf8_lossy(&o.stdout).to_string();
                                    if diff_text.trim().is_empty() { None } else { Some(diff_text) }
                                })
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };

                let _ = event_tx.send(AppEvent::AgentLoopToolResult {
                    tool_name: call.name.clone(),
                    output: output.clone(),
                    is_error,
                    duration_ms,
                    diff,
                }).await;


                // Push FULL content to agent context (not truncated)
                // Dual-View pattern: ALL tool results give full output to agent, truncated to UI
                let agent_content = if !is_error {
                    // All non-error results: give full output to agent for reasoning
                    if is_read && !file_key.is_empty() {
                        read_cache.insert(file_key, full_output.clone());
                    }
                    full_output
                } else {
                    output
                };
                
                // Generate unique tool_call_id for proper call-result correlation
                let call_id = format!("call_{}", call_history.len());
                call_order += 1;
                
                messages.push(LlmMessage {
                    role: MessageRole::Tool,
                    content: agent_content,
                    tool_call_id: Some(call_id),
                    tool_name: Some(call.name.clone()),
                    tool_calls: None,
                });
            }

            // If this was the last iteration and we still have tool calls,
            // force one final LLM call without tools to get a summary.
            if iteration == self.max_iterations - 1 {
                info!("AGENT_LOOP | max_iterations reached, forcing final summary");
                match Self::force_summary(provider, messages, event_tx).await {
                    Ok(summary) => {
                        final_content = summary;
                    }
                    Err(e) => {
                        warn!("AGENT_LOOP | summary failed: {}", e);
                        if final_content.is_empty() {
                            final_content = "I reached the maximum number of tool calls. Please ask me to continue.".to_string();
                        }
                    }
                }
                break;
            }
        }

        let _ = event_tx.send(AppEvent::LlmResponseEnd {
            input_tokens: total_input_tokens as u32,
            output_tokens: total_output_tokens as u32,
        }).await;

        Ok(AgentLoopResult {
            content: final_content,
            input_tokens: total_input_tokens,
            output_tokens: total_output_tokens,
        })
    }

    async fn force_summary(
        provider: &dyn LlmProvider,
        messages: &[LlmMessage],
        event_tx: &mpsc::Sender<AppEvent>,
    ) -> Result<String, LlmError> {
        let mut summary_messages = messages.to_vec();
        summary_messages.push(LlmMessage {
            role: MessageRole::User,
            content: "Summarize what you've found so far. Do not use any more tools — provide your final answer now.".to_string(),
            tool_call_id: None,
            tool_name: None,
            tool_calls: None,
        });

        let request = LlmRequest {
            messages: summary_messages,
            max_tokens: 4096,
            temperature: 0.5,
            tools: None,
            tool_choice: None,
        thinking: true,
        };

        let stream = provider.generate_response_stream(&request).await?;
        let mut content = String::new();
        let mut stream = Box::pin(stream);

        while let Some(chunk_result) = stream.next().await {
            match chunk_result {
                Ok(chunk) => {
                    if !chunk.content.is_empty() {
                        content.push_str(&chunk.content);
                        let _ = event_tx.send(AppEvent::LlmResponseChunk(chunk.content)).await;
                    }
                }
                Err(e) => {
                    warn!("AGENT_LOOP_SUMMARY_ERR | error={}", e);
                    break;
                }
            }
        }

        if content.is_empty() {
            Err(LlmError::Provider("Summary produced empty content".to_string()))
        } else {
            Ok(content)
        }
    }
}

impl Default for AgentLoop {
    fn default() -> Self {
        Self::new()
    }
}

pub struct AgentLoopResult {
    pub content: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
}
