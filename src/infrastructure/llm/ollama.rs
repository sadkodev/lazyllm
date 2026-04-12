use crate::application::log_debug;
use crate::{
    application::ports::llm_provider::LlmProvider,
    domain::llm::{LlmError, LlmRequest},
};
use async_trait::async_trait;
use futures::{Stream, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::pin::Pin;

#[derive(Debug, Serialize, Deserialize)]
struct OllamaTool {
    list: Vec<String>,
}

#[derive(Debug, Serialize)]
struct OllamaChatRequest {
    model: String,
    messages: Vec<OllamaMessage>,
    tools: Option<OllamaTool>,
    think: bool,
    options: Option<OllamaOptions>,
    stream: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct OllamaMessage {
    role: String,
    content: String,
}

#[derive(Debug, Serialize)]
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
    models: Vec<OllamaModel>,
}

#[derive(Debug, Deserialize)]
struct OllamaModel {
    name: String,
}

pub struct OllamaProvider {
    client: Client,
    base_url: String,
    model: String,
    timeout_secs: u64,
}

impl OllamaProvider {
    pub fn new(base_url: String, model: String, timeout_secs: u64) -> Self {
        Self {
            client: Client::new(),
            base_url,
            model,
            timeout_secs,
        }
    }
}

#[async_trait]
impl LlmProvider for OllamaProvider {
    async fn generate_response_stream(
        &self,
        request: &LlmRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<String, LlmError>> + Send>>, LlmError> {
        let url = format!("{}/api/chat", self.base_url);
        log_debug(format!(
            "Ollama Request -> URL: {}, Model: {}",
            url, self.model
        ));

        let ollama_req = OllamaChatRequest {
            model: self.model.clone(),
            messages: vec![OllamaMessage {
                role: "user".to_string(),
                content: request.prompt.clone(),
            }],
            tools: None,
            think: false,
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
            .map_err(|e| {
                log_debug(format!("Ollama Network Error: {}", e));
                LlmError::Transport(e.to_string())
            })?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            log_debug(format!(
                "Ollama API Error -> Status: {}, Body: {}",
                status, body
            ));
            return Err(LlmError::Provider(format!(
                "Ollama returned status {}: {}",
                status, body
            )));
        }

        let stream = resp.bytes_stream().map(|chunk_result| {
            chunk_result
                .map_err(|e| {
                    log_debug(format!("Ollama Stream Chunk Error: {}", e));
                    LlmError::Transport(e.to_string())
                })
                .and_then(|chunk| {
                    let text = String::from_utf8_lossy(&chunk);
                    text.lines()
                        .filter(|line| !line.trim().is_empty())
                        .map(|line| {
                            serde_json::from_str::<OllamaChatStreamResponse>(line)
                                .map_err(|e| {
                                    log_debug(format!("Failed to parse Ollama JSON chunk: {}", e));
                                    LlmError::Parse(format!("Failed to parse chunk: {}", e))
                                })
                                .map(|response| response.message.content)
                        })
                        .collect::<Result<Vec<_>, _>>()
                        .map(|chunks| chunks.join(""))
                })
        });

        Ok(Box::pin(stream))
    }

    async fn generate_status(
        &self,
    ) -> Result<crate::application::ports::llm_provider::StatusLLM, LlmError> {
        Ok(crate::application::ports::llm_provider::StatusLLM::Ready)
    }

    async fn list_models(&self) -> Result<Vec<String>, LlmError> {
        let url = format!("{}/api/tags", self.base_url);
        let resp = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|e| LlmError::Transport(e.to_string()))?;

        if !resp.status().is_success() {
            return Err(LlmError::Provider(format!(
                "Ollama tags failed: {}",
                resp.status()
            )));
        }

        let tags: OllamaTagsResponse = resp
            .json()
            .await
            .map_err(|e| LlmError::Parse(e.to_string()))?;
        Ok(tags.models.into_iter().map(|m| m.name).collect())
    }
}
