use async_trait::async_trait;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::pin::Pin;

use crate::provider::{LlmProvider, StatusLLM};
use lazyllm_core::events::ModelInfo;
use crate::model_info_cache::{ModelInfoCache, CachedModelInfo, ContextSource};
use tracing::{info, warn, error};
use lazyllm_core::llm::{LlmError, LlmRequest, NativeToolCall, StreamChunk};
use lazyllm_core::model_profile::ModelProfile;

pub fn resolve_context_limit_by_family(model_name: &str) -> usize {
        let base = model_name.split(':').next().unwrap_or(model_name);
        if base.contains("gemma4") || base.contains("gemma-4") { 131072 }
        else if base.contains("gemma3") || base.contains("gemma-3") { 131072 }
        else if base.contains("phi3") || base.contains("phi4") { 131072 }
        else if base.contains("llama3") || base.contains("llama-3") { 131072 }
        else if base.contains("mistral") || base.contains(" Mixtral") { 131072 }
        else if base.contains("qwen") { 131072 }
        else if base.contains("deepseek") { 131072 }
        else if base.contains("kimi") || base.contains("moonshot") { 262144 }
        else if base.contains("glm") { 131072 }
        else if base.contains("enterprise") || base.contains("entreprise") { 262144 }
        else if base.contains("gemini") || base.contains("gpt") || base.contains("claude") { 128000 }
        else if base.contains("command") || base.contains("anthropic") { 200000 }
        else {
            tracing::warn!("Unknown model '{}' in context limit resolution, using 32768", model_name);
            32768
        }
    }

pub struct OllamaProvider {
    base_url: String,
    model: String,
    timeout_secs: u64,
    client: reqwest::Client,
    cached_context_limit: Option<usize>,
    model_info_cache: std::sync::RwLock<ModelInfoCache>,
    profile: tokio::sync::OnceCell<ModelProfile>,
    /// Largest `num_ctx` requested so far: it never shrinks, because a
    /// different `num_ctx` makes Ollama reload the model.
    num_ctx_floor: std::sync::atomic::AtomicU32,
}

/// Smallest context window requested from a local model.
const NUM_CTX_MIN: usize = 8192;
/// Room left for the answer when sizing `num_ctx` (the prompt is what Ollama
/// truncates when it does not fit, silently, from the start).
const OUTPUT_RESERVE_TOKENS: usize = 4096;
/// How long Ollama keeps the model (and its prompt cache) loaded after a
/// request. Its default, 5 minutes, unloads it while the user reads and
/// types, and the next turn reloads the weights and reprocesses everything.
const DEFAULT_KEEP_ALIVE: &str = "30m";

/// `num_ctx` for a prompt of `prompt_chars`: the next power of two (from
/// `NUM_CTX_MIN`, never below `floor`) that fits the prompt plus the answer,
/// capped at `limit` (0 = no cap). Powers of two keep reloads rare.
fn sized_num_ctx(prompt_chars: usize, limit: usize, floor: usize) -> usize {
    // ~3 chars per token: code and JSON tokenize denser than prose.
    let needed = prompt_chars.div_ceil(3) + OUTPUT_RESERVE_TOKENS;
    let mut ctx = NUM_CTX_MIN.max(floor);
    while ctx < needed {
        ctx *= 2;
    }
    if limit > 0 { ctx.min(limit) } else { ctx }
}

/// Cloud models run on the provider's side: `num_ctx` does not apply.
fn is_cloud_model(model: &str) -> bool {
    model.ends_with(":cloud") || model.ends_with("-cloud")
}

/// Optional cap on the context window (env `LAZYLLM_OLLAMA_MAX_CTX`), for
/// GPUs that cannot hold a model's full context.
fn max_ctx_override() -> Option<usize> {
    std::env::var("LAZYLLM_OLLAMA_MAX_CTX").ok()?.trim().parse().ok().filter(|&n| n >= 2048)
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct OllamaToolCallFunction {
    name: String,
    arguments: Value,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct OllamaToolCall {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(rename = "type", default = "default_tool_call_type")]
    r#type: String,
    function: OllamaToolCallFunction,
}

fn default_tool_call_type() -> String {
    "function".to_string()
}

#[derive(Serialize, Deserialize, Debug)]
struct OllamaMessage {
    role: String,
    content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<OllamaToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)]
enum ToolChoice {
    None,
    Auto,
    Any,
}

#[derive(Serialize, Deserialize, Debug)]
struct OllamaChatRequest {
    model: String,
    messages: Vec<OllamaMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_choice: Option<Value>,
    stream: bool,
    /// Reasoning switch. Ollama reads it ONLY at the top level (it ignores
    /// `options.thinking`). Omitted for models without the capability, which
    /// reject `think: true`.
    #[serde(skip_serializing_if = "Option::is_none")]
    think: Option<bool>,
    options: Option<OllamaOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    keep_alive: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct OllamaOptions {
    temperature: Option<f32>,
    num_predict: Option<u32>,
    /// Context window. Without it Ollama uses its small default and cuts the
    /// start of longer prompts (system prompt included).
    #[serde(skip_serializing_if = "Option::is_none")]
    num_ctx: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_k: Option<u32>,
}

/// One parsed NDJSON line of an Ollama `/api/chat` stream.
#[derive(Debug, Default)]
struct StreamLine {
    content: String,
    thinking: String,
    tool_calls: Vec<OllamaToolCall>,
    done: bool,
    done_reason: Option<String>,
    prompt_eval_count: Option<u64>,
    prompt_eval_ns: Option<u64>,
    eval_count: Option<u64>,
}

fn parse_stream_line(line: &str) -> Option<StreamLine> {
    let value: Value = serde_json::from_str(line).ok()?;
    let message = value.get("message");
    let text = |key: &str| {
        message
            .and_then(|m| m.get(key))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let tool_calls = message
        .and_then(|m| m.get("tool_calls"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter().filter_map(|item| {
                let func = item.get("function")?;
                Some(OllamaToolCall {
                    id: item.get("id").and_then(Value::as_str).map(str::to_string),
                    r#type: item.get("type").and_then(Value::as_str).unwrap_or("function").to_string(),
                    function: OllamaToolCallFunction {
                        name: func.get("name")?.as_str()?.to_string(),
                        arguments: func.get("arguments").cloned().unwrap_or_else(|| json!({})),
                    },
                })
            }).collect()
        })
        .unwrap_or_default();
    Some(StreamLine {
        content: text("content"),
        thinking: text("thinking"),
        tool_calls,
        done: value.get("done").and_then(Value::as_bool).unwrap_or(false),
        done_reason: value.get("done_reason").and_then(Value::as_str).map(str::to_string),
        prompt_eval_count: value.get("prompt_eval_count").and_then(Value::as_u64),
        prompt_eval_ns: value.get("prompt_eval_duration").and_then(Value::as_u64),
        eval_count: value.get("eval_count").and_then(Value::as_u64),
    })
}

#[derive(Debug, Deserialize)]
struct OllamaTagsResponse {
    models: Vec<OllamaModelItem>,
}

#[derive(Debug, Deserialize)]
struct OllamaModelItem {
    name: String,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct OllamaShowResponse {
    #[serde(default)]
    details: Option<OllamaShowDetails>,
    #[serde(default)]
    capabilities: Option<Vec<String>>,
    modelfile: Option<String>,
    parameters: Option<String>,
    template: Option<String>,
    system: Option<String>,
    model_info: Option<HashMap<String, Value>>,
}

#[derive(Debug, Deserialize)]
struct OllamaShowDetails {
    #[serde(default)]
    parameter_size: Option<String>,
}

impl OllamaProvider {
    /// Builds the model profile from `/api/show` (parameter size and
    /// capabilities), falling back to the model name when unreachable.
    async fn fetch_model_profile(&self) -> ModelProfile {
        let url = format!("{}/api/show", self.base_url);
        let show = async {
            self.client
                .post(&url)
                .json(&json!({ "model": self.model }))
                .timeout(std::time::Duration::from_secs(10))
                .send()
                .await
                .ok()?
                .json::<OllamaShowResponse>()
                .await
                .ok()
        };
        let profile = match show.await {
            Some(info) => ModelProfile::from_metadata(
                &self.model,
                info.details.as_ref().and_then(|d| d.parameter_size.as_deref()),
                info.capabilities.as_deref(),
            ),
            None => ModelProfile::from_name(&self.model),
        };
        info!(
            "MODEL_PROFILE | model={} | tier={} | params_b={:?} | tools={} | thinking={} | policy={:?}",
            profile.name, profile.tier, profile.params_b, profile.supports_tools,
            profile.supports_thinking, profile.policy()
        );
        profile
    }

    #[must_use]
    pub fn new(base_url: String, model: String) -> Self {
        Self {
            base_url,
            model,
            timeout_secs: 60,
            client: reqwest::Client::new(),
            cached_context_limit: None,
            model_info_cache: std::sync::RwLock::new(ModelInfoCache::load()),
            profile: tokio::sync::OnceCell::new(),
            num_ctx_floor: std::sync::atomic::AtomicU32::new(0),
        }
    }

    #[must_use]
    pub fn new_with_timeout(base_url: String, model: String, timeout_secs: u64) -> Self {
        Self {
            base_url,
            model,
            timeout_secs,
            client: reqwest::Client::new(),
            cached_context_limit: None,
            model_info_cache: std::sync::RwLock::new(ModelInfoCache::load()),
            profile: tokio::sync::OnceCell::new(),
            num_ctx_floor: std::sync::atomic::AtomicU32::new(0),
        }
    }

    /// Context length the model supports (from `/api/show`, cached).
    fn model_context_limit(&self) -> usize {
        if let Some(limit) = self.cached_context_limit {
            return limit;
        }
        let base_name: String = self.model.split(':').next().unwrap_or(&self.model).to_string();
        let cache = self.model_info_cache.read().expect("RwLock poisoned");
        for key in [&self.model, &base_name, &self.model.replace(":cloud", ""), &self.model.replace(":latest", "")] {
            if let Some((limit, source)) = cache.get_context_length(key) {
                tracing::info!(
                    "Ollama context limit {} for '{}' (matched key: {}) from cache (source: {:?})",
                    limit, self.model, key, source
                );
                return limit as usize;
            }
        }
        let fallback = resolve_context_limit_by_family(&self.model);
        tracing::info!("Ollama context limit {} for '{}' from heuristic fallback", fallback, self.model);
        fallback
    }

    async fn fetch_model_context_length(&self, model_name: &str) -> usize {
        let url = format!("{}/api/show", self.base_url);
        let req = json!({ "name": model_name });

        if let Ok(resp) = self.client.post(&url).json(&req).send().await
            && let Ok(show_info) = resp.json::<OllamaShowResponse>().await {
                if let Some(info) = &show_info.model_info {
                    for (key, val) in info {
                        if key.ends_with(".context_length")
                            && let Some(ctx) = val.as_u64() {
                                tracing::info!(
                                    "Ollama model_info {} context_length = {} for {}",
                                    key, ctx, model_name
                                );
                                return ctx as usize;
                            }
                    }
                }

                if let Some(params) = &show_info.parameters {
                    for line in params.lines() {
                        if line.contains("num_ctx")
                            && let Some(val) = line.split_whitespace().last()
                                && let Ok(ctx) = val.parse::<usize>() {
                                    return ctx;
                                }
                    }
                }

                if let Some(mf) = &show_info.modelfile {
                    for line in mf.lines() {
                        if line.to_lowercase().contains("parameter num_ctx")
                            && let Some(val) = line.split_whitespace().last()
                                && let Ok(ctx) = val.parse::<usize>() {
                                    return ctx;
                                }
                    }
                }
            }

        let fallback = resolve_context_limit_by_family(model_name);
        tracing::warn!("Ollama fallback context limit {} for model '{}'", fallback, model_name);
        fallback
    }
}

#[async_trait]
impl LlmProvider for OllamaProvider {
    async fn generate_response_stream(
        &self,
        request: &LlmRequest,
    ) -> Result<Pin<Box<dyn futures::Stream<Item = Result<StreamChunk, LlmError>> + Send>>, LlmError> {
        let url = format!("{}/api/chat", self.base_url);

        let ollama_messages: Vec<OllamaMessage> = request.messages.iter().map(|msg| {
            let role = match msg.role {
                lazyllm_core::message::MessageRole::User => "user".to_string(),
                lazyllm_core::message::MessageRole::Assistant => "assistant".to_string(),
                lazyllm_core::message::MessageRole::System => "system".to_string(),
                lazyllm_core::message::MessageRole::Tool => "tool".to_string(),
            };

            let ollama_tool_calls = msg.tool_calls.as_ref().map(|calls| {
                calls.iter().map(|tc| OllamaToolCall {
                    id: tc.id.clone(),
                    r#type: "function".to_string(),
                    function: OllamaToolCallFunction {
                        name: tc.name.clone(),
                        arguments: tc.arguments.clone(),
                    },
                }).collect::<Vec<_>>()
            });

            // For Tool messages, use tool_call_id if available
            let tool_call_id = msg.tool_call_id.clone()
                .or_else(|| msg.tool_calls.as_ref().and_then(|calls| calls.first().and_then(|c| c.id.clone())));

            OllamaMessage {
                role,
                content: msg.content.clone(),
                tool_calls: ollama_tool_calls,
                tool_call_id,
                name: msg.tool_name.clone(),
            }
        }).collect();

        let is_gemma4 = self.model.contains("gemma4") || self.model.contains("gemma-4");
        let num_ctx = (!is_cloud_model(&self.model)).then(|| {
            use std::sync::atomic::Ordering;
            let prompt_chars: usize = request.messages.iter().map(|m| {
                m.content.len()
                    + m.tool_calls.as_ref().map_or(0, |c| c.iter().map(|c| c.name.len() + c.arguments.to_string().len()).sum())
            }).sum::<usize>()
                + request.tools.as_ref().map_or(0, |t| serde_json::to_string(t).map_or(0, |s| s.len()));
            let floor = self.num_ctx_floor.load(Ordering::Relaxed) as usize;
            let ctx = sized_num_ctx(prompt_chars, self.get_context_limit(), floor);
            if prompt_chars.div_ceil(3) + OUTPUT_RESERVE_TOKENS > ctx {
                tracing::warn!("OLLAMA_CTX | prompt ~{} tokens does not fit num_ctx={ctx}: Ollama will cut its start", prompt_chars.div_ceil(3));
            }
            let ctx = u32::try_from(ctx).unwrap_or(u32::MAX);
            self.num_ctx_floor.fetch_max(ctx, Ordering::Relaxed);
            ctx
        });
        let ollama_options = OllamaOptions {
            temperature: Some(request.temperature),
            num_predict: Some(request.max_tokens),
            num_ctx,
            top_p: if is_gemma4 { Some(0.95) } else { None },
            top_k: if is_gemma4 { Some(64) } else { None },
        };
        let profile = self.model_profile().await;
        let think = profile.supports_thinking
            .then_some(request.thinking && profile.policy().thinking);

        let ollama_tools = request.tools.as_ref().map(|defs| {
            json!(defs.iter().map(|d| {
                json!({
                    "type": "function",
                    "function": {
                        "name": d.name,
                        "description": d.description,
                        "parameters": d.parameters,
                    }
                })
            }).collect::<Vec<_>>())
        });

        let ollama_tool_choice = request.tool_choice.as_ref().map(|tc| {
            match tc.as_str() {
                "none" => json!("none"),
                "required" | "any" => json!("required"),
                _ => json!("auto"),
            }
        });

        let ollama_req = OllamaChatRequest {
            model: self.model.clone(),
            messages: ollama_messages,
            tools: ollama_tools,
            tool_choice: ollama_tool_choice,
            options: Some(ollama_options),
            stream: true,
            think,
            keep_alive: Some(
                std::env::var("LAZYLLM_OLLAMA_KEEP_ALIVE").unwrap_or_else(|_| DEFAULT_KEEP_ALIVE.to_string()),
            ),
        };

        info!(
            "LLM_REQ → POST {} | model={} | tier={} | think={:?} | msgs={} | max_tok={} | num_ctx={:?} | temp={:.1} | tools={} | top_p={:?} | top_k={:?}",
            url, self.model, profile.tier, think, request.messages.len(), request.max_tokens, num_ctx, request.temperature,
            request.tools.as_ref().map_or(0, std::vec::Vec::len),
            if is_gemma4 { Some(0.95_f32) } else { None::<f32> },
            if is_gemma4 { Some(64_u32) } else { None::<u32> }
        );

        let resp = self
            .client
            .post(&url)
            .json(&ollama_req)
            .timeout(std::time::Duration::from_secs(self.timeout_secs))
            .send()
            .await
            .map_err(|e| LlmError::Transport(e.to_string()))?;

        info!(
            "LLM_REQ ← status={} | content_type={:?}",
            resp.status(),
            resp.headers().get("content-type").map(|v| v.to_str().unwrap_or("?"))
        );

        if !resp.status().is_success() {
            let status = resp.status();
            let err_text = resp.text().await.unwrap_or_default();
            error!(
                "LLM_ERR | status={} | body_preview={}",
                status,
                &err_text.chars().take(200).collect::<String>()
            );
            return Err(LlmError::Provider(format!(
                "Ollama error ({status}): {err_text}"
            )));
        }

        // Line buffer: Ollama sends NDJSON (one JSON object per line).
        // reqwest's bytes_stream() can split a single line across multiple
        // chunks. We accumulate partial lines in this buffer and only
        // parse complete lines (terminated by \n).
        let line_buffer: std::sync::Arc<tokio::sync::Mutex<String>> =
            std::sync::Arc::new(tokio::sync::Mutex::new(String::new()));
        let shared_tool_calls: std::sync::Arc<tokio::sync::Mutex<Vec<OllamaToolCall>>> =
            std::sync::Arc::new(tokio::sync::Mutex::new(Vec::new()));

        let stream = resp.bytes_stream().then(move |item| {
            let shared_tc = shared_tool_calls.clone();
            let line_buf = line_buffer.clone();
            async move {
                match item {
                    Ok(bytes) => {
                        let text = String::from_utf8_lossy(&bytes);

                        // Append new bytes to the line buffer
                        let mut buf = line_buf.lock().await;
                        buf.push_str(&text);

                        let mut chunk_content = String::new();
                        let mut chunk_thinking = String::new();
                        let mut finish_reason: Option<String> = None;
                        let mut chunk_tool_calls = Vec::new();
                        let mut is_final = false;
                        let mut input_tokens: Option<u64> = None;
                        let mut output_tokens: Option<u64> = None;
                        let mut prompt_ms: Option<u64> = None;

                        // Process all complete lines (terminated by \n)
                        while let Some(pos) = buf.find('\n') {
                            let line: String = buf.drain(..=pos).collect();
                            let line = line.trim();
                            if line.is_empty() { continue; }
                            if let Some(parsed) = parse_stream_line(line) {
                                chunk_content.push_str(&parsed.content);
                                chunk_thinking.push_str(&parsed.thinking);
                                if !parsed.tool_calls.is_empty() {
                                    info!("OLLAMA_TOOL_CALLS | count={} | names={:?}", parsed.tool_calls.len(), parsed.tool_calls.iter().map(|c| c.function.name.clone()).collect::<Vec<_>>());
                                    let mut guard = shared_tc.lock().await;
                                    guard.extend(parsed.tool_calls);
                                }
                                if parsed.done {
                                    is_final = true;
                                    finish_reason = parsed.done_reason;
                                    if let Some(c) = parsed.prompt_eval_count { input_tokens = Some(c); }
                                    if let Some(c) = parsed.eval_count { output_tokens = Some(c); }
                                    prompt_ms = parsed.prompt_eval_ns.map(|ns| ns / 1_000_000);
                                    info!("OLLAMA_DONE | reason={:?} | prompt={:?} tok in {:?} ms | eval={:?}", finish_reason, input_tokens, prompt_ms, output_tokens);
                                }
                            } else {
                                warn!("OLLAMA_STREAM_PARSE_FAIL | line_len={} | preview={}", line.len(), &line.chars().take(120).collect::<String>());
                            }
                        }
                        // buf now contains a partial line — kept for the next call

                        if is_final {
                            let guard = shared_tc.lock().await;
                            chunk_tool_calls = guard.iter().map(|tc| NativeToolCall {
                                id: tc.id.clone(),
                                name: tc.function.name.clone(),
                                arguments: tc.function.arguments.clone(),
                            }).collect();
                        }

                        Ok(StreamChunk {
                            content: chunk_content,
                            tool_calls: chunk_tool_calls,
                            is_final,
                            input_tokens,
                            output_tokens,
                            thinking: chunk_thinking,
                            finish_reason,
                            cached_tokens: None,
                            prompt_ms,
                        })
                    }
                    Err(e) => Err(LlmError::Transport(e.to_string())),
                }
            }
        });

        Ok(Box::pin(stream))
    }

    async fn generate_status(&self) -> Result<StatusLLM, LlmError> {
        Ok(StatusLLM::Ready)
    }

    async fn list_models(&self) -> Result<Vec<String>, LlmError> {
        let url = format!("{}/api/tags", self.base_url);
        let resp = self.client.get(&url).send().await
            .map_err(|e| LlmError::Transport(e.to_string()))?;

        if resp.status().is_success() {
            let tags: OllamaTagsResponse = resp.json().await
                .map_err(|e| LlmError::Parse(e.to_string()))?;
            Ok(tags.models.into_iter().map(|m| m.name).collect())
        } else {
            Ok(vec![self.model.clone()])
        }
    }

    async fn list_models_detailed(&self) -> Result<Vec<ModelInfo>, LlmError> {
        let url = format!("{}/api/tags", self.base_url);
        let resp = self.client.get(&url).send().await
            .map_err(|e| LlmError::Transport(e.to_string()))?;

        if !resp.status().is_success() {
            return Ok(vec![ModelInfo {
                name: self.model.clone(),
                context_length: Some(8192),
            }]);
        }

        let tags: OllamaTagsResponse = resp.json().await
            .map_err(|e| LlmError::Parse(e.to_string()))?;

        let fetches: Vec<_> = tags.models.into_iter().map(|m| {
            let provider = self;
            async move {
                let ctx_len = provider.fetch_model_context_length(&m.name).await;
                ModelInfo {
                    name: m.name,
                    context_length: Some(ctx_len),
                }
            }
        }).collect();

        let infos = futures::future::join_all(fetches).await;

        {
            let mut cache = self.model_info_cache.write().expect("RwLock poisoned");
            for info in &infos {
                if let Some(ctx_len) = info.context_length {
                    let cache_entry = CachedModelInfo {
                        name: info.name.clone(),
                        context_length: Some(ctx_len as u64),
                        parameter_count: None,
                        quantization: None,
                        family: None,
                        modified_at: std::time::SystemTime::now(),
                        source: ContextSource::ApiShow,
                    };
                    cache.insert(info.name.clone(), cache_entry);
                }
            }
        }

        Ok(infos)
    }

    fn get_context_limit(&self) -> usize {
        let limit = self.model_context_limit();
        match max_ctx_override() {
            Some(cap) if !is_cloud_model(&self.model) => limit.min(cap),
            _ => limit,
        }
    }

    async fn model_profile(&self) -> ModelProfile {
        self.profile.get_or_init(|| self.fetch_model_profile()).await.clone()
    }

    async fn warm_cache(&self) {
        let _ = self.model_profile().await;
        let ctx_len = self.fetch_model_context_length(&self.model).await;
        {
            let mut cache = self.model_info_cache.write().expect("RwLock poisoned");
            let entry = CachedModelInfo {
                name: self.model.clone(),
                context_length: Some(ctx_len as u64),
                parameter_count: None,
                quantization: None,
                family: None,
                modified_at: std::time::SystemTime::now(),
                source: ContextSource::ApiShow,
            };
            cache.insert(self.model.clone(), entry);
        }
        tracing::info!("CACHE_WARM | model={} | context_length={} | source=ApiShow", self.model, ctx_len);
    }
}

#[cfg(test)]
mod stream_tests {
    use super::*;

    #[test]
    fn parses_thinking_and_done_reason() {
        let thinking = parse_stream_line(r#"{"message":{"role":"assistant","content":"","thinking":"hmm"},"done":false}"#).unwrap();
        assert_eq!(thinking.thinking, "hmm");
        assert!(thinking.content.is_empty());

        let done = parse_stream_line(r#"{"message":{"role":"assistant","content":""},"done":true,"done_reason":"length","prompt_eval_count":10,"eval_count":200}"#).unwrap();
        assert!(done.done);
        assert_eq!(done.done_reason.as_deref(), Some("length"));
        assert_eq!(done.eval_count, Some(200));
    }

    #[test]
    fn parses_tool_calls() {
        let line = parse_stream_line(r#"{"message":{"content":"","tool_calls":[{"id":"c1","function":{"name":"read_file","arguments":{"file":"a"}}}]},"done":false}"#).unwrap();
        assert_eq!(line.tool_calls.len(), 1);
        assert_eq!(line.tool_calls[0].function.name, "read_file");
        assert_eq!(line.tool_calls[0].id.as_deref(), Some("c1"));
    }

    #[test]
    fn think_is_top_level_not_in_options() {
        let req = OllamaChatRequest {
            model: "m".into(),
            messages: vec![],
            tools: None,
            tool_choice: None,
            stream: true,
            think: Some(false),
            options: Some(OllamaOptions { temperature: Some(0.3), num_predict: Some(10), num_ctx: Some(8192), top_p: None, top_k: None }),
            keep_alive: Some("30m".into()),
        };
        let v = serde_json::to_value(&req).unwrap();
        assert_eq!(v["think"], json!(false));
        assert!(v["options"].get("thinking").is_none());

        assert_eq!(v["options"]["num_ctx"], json!(8192));
        assert_eq!(v["keep_alive"], json!("30m"));

        let no_cap = OllamaChatRequest { think: None, ..req };
        assert!(serde_json::to_value(&no_cap).unwrap().get("think").is_none());
    }

    #[test]
    fn num_ctx_fits_the_prompt_in_powers_of_two_and_never_shrinks() {
        // Small prompt: the minimum.
        assert_eq!(sized_num_ctx(3_000, 131_072, 0), 8192);
        // 60K chars ≈ 20K tokens + 4K answer → 32K.
        assert_eq!(sized_num_ctx(60_000, 131_072, 0), 32_768);
        // A shorter prompt later keeps the larger window (no reload).
        assert_eq!(sized_num_ctx(3_000, 131_072, 32_768), 32_768);
        // Capped by what the model supports.
        assert_eq!(sized_num_ctx(600_000, 131_072, 0), 131_072);
        assert_eq!(sized_num_ctx(600_000, 0, 0), 262_144);
    }

    #[test]
    fn cloud_models_are_recognised() {
        assert!(is_cloud_model("deepseek-v4.1-flash:cloud"));
        assert!(is_cloud_model("gpt-oss:120b-cloud"));
        assert!(!is_cloud_model("qwen3:8b"));
    }
}
