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
    options: Option<OllamaOptions>,
}

#[derive(Debug, Serialize, Deserialize)]
struct OllamaOptions {
    temperature: Option<f32>,
    num_predict: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_k: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct OllamaChatStreamResponse {
    message: OllamaStreamMessage,
    #[serde(default)]
    done: bool,
    #[serde(default)]
    prompt_eval_count: Option<u64>,
    #[serde(default)]
    eval_count: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct OllamaStreamMessage {
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    content: String,
    #[serde(default)]
    tool_calls: Option<Vec<OllamaToolCall>>,
}

fn parse_stream_line(line: &str) -> Option<(String, Vec<OllamaToolCall>, bool, Option<u64>, Option<u64>)> {
    if let Ok(response) = serde_json::from_str::<OllamaChatStreamResponse>(line) {
        let content = response.message.content;
        let tool_calls = response.message.tool_calls.unwrap_or_default();
        let done = response.done;
        let input_tokens = response.prompt_eval_count;
        let output_tokens = response.eval_count;
        return Some((content, tool_calls, done, input_tokens, output_tokens));
    }
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(line) {
        let content = value.get("message")
            .and_then(|m| m.get("content"))
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .to_string();
        let done = value.get("done")
            .and_then(|d| d.as_bool())
            .unwrap_or(false);
        let input_tokens = value.get("prompt_eval_count")
            .and_then(|v| v.as_u64());
        let output_tokens = value.get("eval_count")
            .and_then(|v| v.as_u64());
        let tool_calls = value.get("message")
            .and_then(|m| m.get("tool_calls"))
            .and_then(|tc| tc.as_array())
            .map(|arr| {
                arr.iter().filter_map(|item| {
                    let func = item.get("function")?;
                    let name = func.get("name")?.as_str()?.to_string();
                    let arguments = func.get("arguments").cloned().unwrap_or(serde_json::Value::Object(serde_json::Map::new()));
                    let id = item.get("id").and_then(|i| i.as_str()).map(|s| s.to_string());
                    Some(OllamaToolCall {
                        id,
                        r#type: item.get("type").and_then(|t| t.as_str()).unwrap_or("function").to_string(),
                        function: OllamaToolCallFunction {
                            name,
                            arguments,
                        },
                    })
                }).collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if !content.is_empty() || !tool_calls.is_empty() || done {
            return Some((content, tool_calls, done, input_tokens, output_tokens));
        }
    }
    None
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
    modelfile: Option<String>,
    parameters: Option<String>,
    template: Option<String>,
    system: Option<String>,
    model_info: Option<HashMap<String, Value>>,
}

impl OllamaProvider {
    pub fn new(base_url: String, model: String) -> Self {
        Self {
            base_url,
            model,
            timeout_secs: 60,
            client: reqwest::Client::new(),
            cached_context_limit: None,
            model_info_cache: std::sync::RwLock::new(ModelInfoCache::load()),
        }
    }

    pub fn new_with_timeout(base_url: String, model: String, timeout_secs: u64) -> Self {
        Self {
            base_url,
            model,
            timeout_secs,
            client: reqwest::Client::new(),
            cached_context_limit: None,
            model_info_cache: std::sync::RwLock::new(ModelInfoCache::load()),
        }
    }

    async fn fetch_model_context_length(&self, model_name: &str) -> usize {
        let url = format!("{}/api/show", self.base_url);
        let req = json!({ "name": model_name });

        if let Ok(resp) = self.client.post(&url).json(&req).send().await {
            if let Ok(show_info) = resp.json::<OllamaShowResponse>().await {
                if let Some(info) = &show_info.model_info {
                    for (key, val) in info.iter() {
                        if key.ends_with(".context_length") {
                            if let Some(ctx) = val.as_u64() {
                                tracing::info!(
                                    "Ollama model_info {} context_length = {} for {}",
                                    key, ctx, model_name
                                );
                                return ctx as usize;
                            }
                        }
                    }
                }

                if let Some(params) = &show_info.parameters {
                    for line in params.lines() {
                        if line.contains("num_ctx") {
                            if let Some(val) = line.split_whitespace().last() {
                                if let Ok(ctx) = val.parse::<usize>() {
                                    return ctx;
                                }
                            }
                        }
                    }
                }

                if let Some(mf) = &show_info.modelfile {
                    for line in mf.lines() {
                        if line.to_lowercase().contains("parameter num_ctx") {
                            if let Some(val) = line.split_whitespace().last() {
                                if let Ok(ctx) = val.parse::<usize>() {
                                    return ctx;
                                }
                            }
                        }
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
        let ollama_options = OllamaOptions {
            temperature: Some(request.temperature),
            num_predict: Some(request.max_tokens),
            top_p: if is_gemma4 { Some(0.95) } else { None },
            top_k: if is_gemma4 { Some(64) } else { None },
            thinking: if request.thinking { Some(true) } else { Some(false) },
        };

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
        };

        info!(
            "LLM_REQ → POST {} | model={} | msgs={} | max_tok={} | temp={:.1} | tools={} | top_p={:?} | top_k={:?}",
            url, self.model, request.messages.len(), request.max_tokens, request.temperature,
            request.tools.as_ref().map(|t| t.len()).unwrap_or(0),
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
                "Ollama error ({}): {}",
                status,
                err_text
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
                        let mut chunk_tool_calls = Vec::new();
                        let mut is_final = false;
                        let mut input_tokens: Option<u64> = None;
                        let mut output_tokens: Option<u64> = None;

                        // Process all complete lines (terminated by \n)
                        while let Some(pos) = buf.find('\n') {
                            let line: String = buf.drain(..=pos).collect();
                            let line = line.trim();
                            if line.is_empty() { continue; }
                            if let Some((content, tool_calls, done, prompt_eval, eval)) = parse_stream_line(line) {
                                chunk_content.push_str(&content);
                                if !tool_calls.is_empty() {
                                    info!("OLLAMA_TOOL_CALLS | count={} | names={:?}", tool_calls.len(), tool_calls.iter().map(|c| c.function.name.clone()).collect::<Vec<_>>());
                                    let mut guard = shared_tc.lock().await;
                                    guard.extend(tool_calls);
                                }
                                if done {
                                    is_final = true;
                                    if let Some(c) = prompt_eval { input_tokens = Some(c); }
                                    if let Some(c) = eval { output_tokens = Some(c); }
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

    async fn warm_cache(&self) {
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
