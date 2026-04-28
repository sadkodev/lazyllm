use async_trait::async_trait;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::pin::Pin;

use crate::application::ports::llm_provider::{LlmProvider, StatusLLM, ModelInfo};
use crate::domain::llm::{LlmError, LlmRequest};

pub struct OllamaProvider {
    base_url: String,
    model: String,
    timeout_secs: u64,
    client: reqwest::Client,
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
}

#[derive(Debug, Deserialize)]
struct OllamaChatStreamResponse {
    message: OllamaMessage,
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
}

impl OllamaProvider {
    pub fn new(base_url: String, model: String) -> Self {
        Self {
            base_url,
            model,
            timeout_secs: 60,
            client: reqwest::Client::new(),
        }
    }

    async fn fetch_model_context_length(&self, model_name: &str) -> usize {
        let url = format!("{}/api/show", self.base_url);
        let req = json!({ "name": model_name });
        
        if let Ok(resp) = self.client.post(&url).json(&req).send().await {
            if let Ok(show_info) = resp.json::<OllamaShowResponse>().await {
                // Parse parameters string looking for num_ctx
                if let Some(params) = show_info.parameters {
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
                
                // Fallback parsing from modelfile if parameters didn't have it
                if let Some(mf) = show_info.modelfile {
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
        
        // Final smart heuristic fallback if API doesn't provide it
        if model_name.contains("llama3") || model_name.contains("qwen") { 8192 }
        else if model_name.contains("phi3") || model_name.contains("mistral") { 32768 }
        else { 4096 }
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

        let ollama_req = OllamaChatRequest {
            model: self.model.clone(),
            messages: ollama_messages,
            tools: None,
            options: Some(OllamaOptions {
                temperature: Some(request.temperature),
                num_predict: Some(request.max_tokens),
            }),
            stream: true,
        };

        let resp = self
            .client
            .post(&url)
            .json(&ollama_req)
            .timeout(std::time::Duration::from_secs(self.timeout_secs))
            .send()
            .await
            .map_err(|e| LlmError::Transport(e.to_string()))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let err_text = resp.text().await.unwrap_or_default();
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
                    
                    for line in text.lines() {
                        if line.is_empty() { continue; }
                        if let Ok(response) = serde_json::from_str::<OllamaChatStreamResponse>(line) {
                            result.push_str(&response.message.content);
                        }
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

    async fn list_models_detailed(&self) -> Result<Vec<ModelInfo>, LlmError> {
        let url = format!("{}/api/tags", self.base_url);
        let resp = self.client.get(&url).send().await
            .map_err(|e| LlmError::Transport(e.to_string()))?;
        
        if resp.status().is_success() {
            let tags: OllamaTagsResponse = resp.json().await
                .map_err(|e| LlmError::Parse(e.to_string()))?;
            
            let mut infos = Vec::new();
            for m in tags.models {
                // REAL FETCH: Get info for each model concurrently (ideally)
                // For now, we fetch sequentially but from the REAL Ollama API
                let ctx_len = self.fetch_model_context_length(&m.name).await;

                infos.push(ModelInfo {
                    name: m.name,
                    context_length: Some(ctx_len),
                });
            }
            Ok(infos)
        } else {
            Ok(vec![ModelInfo {
                name: self.model.clone(),
                context_length: Some(4096),
            }])
        }
    }

    fn get_context_limit(&self) -> usize {
        // Since get_context_limit is sync, we use a heuristic or we should have 
        // cached it during initialization. For now, keep heuristic for the bar,
        // but the PICKER will show the truth.
        if self.model.contains("llama3") || self.model.contains("qwen") { 8192 }
        else if self.model.contains("phi3") { 128000 }
        else { 4096 }
    }
}
