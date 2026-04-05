use std::pin::Pin;

use crate::{
    application::ports::llm_provider::LlmProvider,
    domain::llm::{LlmError, LlmRequest},
};
use async_trait::async_trait;
use futures::{Stream, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize)]
struct GeminiRequest {
    contents: Vec<GeminiContent>,
    #[serde(rename = "generationConfig")]
    generation_config: GeminiGenerationConfig,
}

#[derive(Debug, Serialize)]
struct GeminiContent {
    parts: Vec<GeminiPart>,
}

#[derive(Debug, Serialize)]
struct GeminiPart {
    text: String,
}

#[derive(Debug, Serialize)]
struct GeminiGenerationConfig {
    temperature: f32,
    #[serde(rename = "maxOutputTokens")]
    max_output_tokens: u32,
}

#[derive(Debug, Deserialize)]
struct GeminiStreamResponse {
    candidates: Option<Vec<GeminiCandidate>>,
}

#[derive(Debug, Deserialize)]
struct GeminiCandidate {
    content: Option<GeminiResponseContent>,
}

#[derive(Debug, Deserialize)]
struct GeminiResponseContent {
    parts: Vec<GeminiResponsePart>,
}

#[derive(Debug, Deserialize)]
struct GeminiResponsePart {
    text: Option<String>,
}

pub struct GeminiProvider {
    client: Client,
    api_key: String,
    model: String,
    timeout_secs: u64,
}

impl GeminiProvider {
    /// Creates a new Gemini provider with the specified API key and model.
    pub fn new(api_key: String, model: String, timeout_secs: u64) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model,
            timeout_secs,
        }
    }
}

#[async_trait]
impl LlmProvider for GeminiProvider {
    async fn generate_response_stream(
        &self,
        request: &LlmRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<String, LlmError>> + Send>>, LlmError> {
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:streamGenerateContent?key={}",
            self.model, self.api_key
        );

        let gemini_req = GeminiRequest {
            contents: vec![GeminiContent {
                parts: vec![GeminiPart {
                    text: request.prompt.clone(),
                }],
            }],
            generation_config: GeminiGenerationConfig {
                temperature: request.temperature,
                max_output_tokens: request.max_tokens,
            },
        };

        let resp = self
            .client
            .post(&url)
            .json(&gemini_req)
            .timeout(std::time::Duration::from_secs(self.timeout_secs))
            .send()
            .await
            .map_err(|e| LlmError::Transport(e.to_string()))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(LlmError::Provider(format!(
                "Gemini returned status {}: {}",
                status, body
            )));
        }

        let stream = resp.bytes_stream().map(|chunk_result| {
            chunk_result
                .map_err(|e| LlmError::Transport(e.to_string()))
                .and_then(|chunk| {
                    let text = String::from_utf8_lossy(&chunk);
                    let results: Result<Vec<String>, LlmError> = text
                        .lines()
                        .filter(|line| !line.trim().is_empty())
                        .filter_map(|line| {
                            match line.strip_prefix("data: ") {
                                Some("[DONE]") => None, 
                                Some(json_content) if !json_content.trim().is_empty() => {
                                    Some(json_content)
                                }
                                _ => None, 
                            }
                        })
                        .map(|json_str| {
                            serde_json::from_str::<GeminiStreamResponse>(json_str)
                                .map_err(|e| {
                                    LlmError::Parse(format!("Failed to parse chunk: {}", e))
                                })
                                .and_then(|response| {
                                    response
                                        .candidates
                                        .and_then(|candidates| candidates.into_iter().next())
                                        .and_then(|candidate| candidate.content)
                                        .and_then(|content| content.parts.into_iter().next())
                                        .and_then(|part| part.text)
                                        .ok_or_else(|| {
                                            LlmError::Parse(
                                                "No text content in response".to_string(),
                                            )
                                        })
                                })
                        })
                        .collect();

                    results.map(|chunks| chunks.join(""))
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
        // Gemini usually has a fixed list or requires a separate API call.
        // For simplicity, we return common ones.
        Ok(vec![
            "gemini-1.5-pro".to_string(),
            "gemini-1.5-flash".to_string(),
            "gemini-pro".to_string(),
        ])
    }
}
