use async_trait::async_trait;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::pin::Pin;

use crate::application::ports::llm_provider::{LlmProvider, StatusLLM, ModelInfo};
use tracing::{info, warn, error};
use crate::domain::llm::{LlmError, LlmRequest};

pub struct OllamaProvider {
    base_url: String,
    model: String,
    timeout_secs: u64,
    client: reqwest::Client,
    /// Cached context limit from the REAL Ollama API (model_info.arch.context_length)
    cached_context_limit: Option<usize>,
}

#[derive(Serialize, Deserialize, Debug)]
struct OllamaMessage {
    role: String,
    content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
}

#[derive(Serialize, Deserialize, Debug)]
struct OllamaChatRequest {
    model: String,
    messages: Vec<OllamaMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Value>,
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
}

#[derive(Debug, Deserialize)]
struct OllamaChatStreamResponse {
    message: OllamaMessage,
    #[serde(default)]
    done: bool,
    #[serde(default)]
    prompt_eval_count: Option<u64>,
    #[serde(default)]
    eval_count: Option<u64>,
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
struct OllamaShowResponse {
    modelfile: Option<String>,
    parameters: Option<String>,
    template: Option<String>,
    system: Option<String>,
    /// REAL source of truth: model architecture metadata (context_length, embedding_length, etc.)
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
        }
    }

    /// Returns the REAL maximum context length from Ollama.
    /// Priority: 1) model_info.*.context_length  2) parameters num_ctx  3) heuristic
    async fn fetch_model_context_length(&self, model_name: &str) -> usize {
        let url = format!("{}/api/show", self.base_url);
        let req = json!({ "name": model_name });

        if let Ok(resp) = self.client.post(&url).json(&req).send().await {
            if let Ok(show_info) = resp.json::<OllamaShowResponse>().await {
                // --- Priority 1: model_info.<arch>.context_length (REAL architectural max) ---
                if let Some(info) = &show_info.model_info {
                    // Look for any key ending with ".context_length"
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

                // --- Priority 2: parameters string num_ctx (user-configured limit) ---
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

                // --- Priority 3: modelfile parameter num_ctx ---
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

        // --- Priority 4: Heuristic fallback (known model families) ---
        let fallback = if model_name.contains("gemma4") || model_name.contains("gemma-4") {
            131072
        } else if model_name.contains("gemma3") || model_name.contains("gemma-3") {
            131072
        } else if model_name.contains("phi3") || model_name.contains("phi4") {
            131072
        } else if model_name.contains("llama3") || model_name.contains("llama-3") {
            131072
        } else if model_name.contains("mistral") || model_name.contains(" Mixtral") {
            131072
        } else if model_name.contains("qwen") {
            131072
        } else if model_name.contains("deepseek") {
            131072
        } else {
            8192
        };
        tracing::warn!(
            "Ollama fallback context limit {} for model '{}'",
            fallback, model_name
        );
        fallback
    }
}

#[async_trait]
impl LlmProvider for OllamaProvider {
    async fn generate_response_stream(
        &self,
        request: &LlmRequest,
    ) -> Result<Pin<Box<dyn futures::Stream<Item = Result<String, LlmError>> + Send>>, LlmError> {
        let url = format!("{}/api/chat", self.base_url);

        let ollama_messages: Vec<OllamaMessage> = request.messages.iter().map(|msg| {
            let role = match msg.role {
                crate::domain::message::MessageRole::User => "user".to_string(),
                crate::domain::message::MessageRole::Assistant => "assistant".to_string(),
                crate::domain::message::MessageRole::System => "system".to_string(),
                crate::domain::message::MessageRole::Tool => "tool".to_string(),
            };

            OllamaMessage {
                role,
                content: msg.content.clone(),
                tool_calls: None,
                tool_call_id: msg.tool_call_id.clone(),
            }
        }).collect();

        let is_gemma4 = self.model.contains("gemma4") || self.model.contains("gemma-4");
        let ollama_options = OllamaOptions {
            temperature: Some(request.temperature),
            num_predict: Some(request.max_tokens),
            top_p: if is_gemma4 { Some(0.95) } else { None },
            top_k: if is_gemma4 { Some(64) } else { None },
        };

        let ollama_req = OllamaChatRequest {
            model: self.model.clone(),
            messages: ollama_messages,
            tools: None,
            options: Some(ollama_options),
            stream: true,
        };

        info!(
            "LLM_REQ → POST {} | model={} | msgs={} | max_tok={} | temp={:.1} | top_p={:?} | top_k={:?}",
            url, self.model, request.messages.len(), request.max_tokens, request.temperature,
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

        let stream = resp.bytes_stream().map(|item| {
            match item {
                Ok(bytes) => {
                    let text = String::from_utf8_lossy(&bytes);
                    let mut result = String::new();
                    let mut input_tokens = 0u64;
                    let mut output_tokens = 0u64;
                    let mut is_final = false;

                    for line in text.lines() {
                        if line.is_empty() { continue; }
                        if let Ok(response) = serde_json::from_str::<OllamaChatStreamResponse>(line) {
                            result.push_str(&response.message.content);
                            if response.done {
                                is_final = true;
                                if let Some(c) = response.prompt_eval_count { input_tokens = c; }
                                if let Some(c) = response.eval_count { output_tokens = c; }
                            }
                        }
                    }
                    // Embed metrics in the final chunk so TUI can extract them
                    if is_final && (input_tokens > 0 || output_tokens > 0) {
                        result.push_str(&format!("__OLLAMA_METRICS__:{},{}\n", input_tokens, output_tokens));
                    }
                    Ok(result)
                }
                Err(e) => Err(LlmError::Transport(e.to_string())),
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

    /// Fetch detailed model info concurrently (parallel /api/show calls).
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

        // Fetch all model details CONCURRENTLY
        let fetches: Vec<_> = tags.models.into_iter().map(|m| {
            let provider = self; // borrow
            async move {
                let ctx_len = provider.fetch_model_context_length(&m.name).await;
                ModelInfo {
                    name: m.name,
                    context_length: Some(ctx_len),
                }
            }
        }).collect();

        let infos = futures::future::join_all(fetches).await;
        Ok(infos)
    }

    fn get_context_limit(&self) -> usize {
        // Return the REAL cached limit if available; heuristic otherwise.
        self.cached_context_limit.unwrap_or_else(|| {
            if self.model.contains("gemma4") || self.model.contains("gemma-4") { 131072 }
            else if self.model.contains("gemma3") || self.model.contains("gemma-3") { 131072 }
            else if self.model.contains("phi3") || self.model.contains("phi4") { 131072 }
            else if self.model.contains("llama3") || self.model.contains("llama-3") { 131072 }
            else if self.model.contains("mistral") || self.model.contains(" Mixtral") { 131072 }
            else if self.model.contains("qwen") { 131072 }
            else if self.model.contains("deepseek") { 131072 }
            else { 8192 }
        })
    }
}
