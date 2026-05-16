use async_trait::async_trait;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use std::pin::Pin;

use crate::application::ports::llm_provider::{LlmProvider, StatusLLM, ModelInfo};
use crate::domain::llm::{LlmError, LlmRequest, StreamChunk};

pub struct GeminiProvider {
    api_key: String,
    model: String,
    client: reqwest::Client,
}

#[derive(Serialize)]
struct GeminiRequest {
    contents: Vec<GeminiContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system_instruction: Option<GeminiContent>,
}

#[derive(Serialize, Deserialize)]
struct GeminiContent {
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<String>,
    parts: Vec<GeminiPart>,
}

#[derive(Serialize, Deserialize)]
struct GeminiPart {
    text: String,
}

#[derive(Deserialize)]
struct GeminiResponse {
    candidates: Vec<GeminiCandidate>,
}

#[derive(Deserialize)]
struct GeminiCandidate {
    content: GeminiContent,
}

impl GeminiProvider {
    pub fn new(api_key: String, model: String) -> Self {
        Self {
            api_key,
            model,
            client: reqwest::Client::new(),
        }
    }
}

#[async_trait]
impl LlmProvider for GeminiProvider {
    async fn generate_response_stream(
        &self,
        request: &LlmRequest,
    ) -> Result<Pin<Box<dyn futures::Stream<Item = Result<StreamChunk, LlmError>> + Send>>, LlmError> {
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:streamGenerateContent?key={}",
            self.model, self.api_key
        );

        let mut system_parts = Vec::new();
        let mut contents = Vec::new();

        for msg in &request.messages {
            match msg.role {
                crate::domain::message::MessageRole::System => {
                    system_parts.push(GeminiPart { text: msg.content.clone() });
                }
                crate::domain::message::MessageRole::User => {
                    contents.push(GeminiContent {
                        role: Some("user".to_string()),
                        parts: vec![GeminiPart { text: msg.content.clone() }],
                    });
                }
                crate::domain::message::MessageRole::Tool => {
                    let content = format!("[TOOL_RESULT: {}]\n{}", msg.tool_name.as_deref().unwrap_or("tool"), msg.content);
                    contents.push(GeminiContent {
                        role: Some("user".to_string()),
                        parts: vec![GeminiPart { text: content }],
                    });
                }
                crate::domain::message::MessageRole::Assistant => {
                    contents.push(GeminiContent {
                        role: Some("model".to_string()),
                        parts: vec![GeminiPart { text: msg.content.clone() }],
                    });
                }
            }
        }

        let system_instruction = if system_parts.is_empty() {
            None
        } else {
            Some(GeminiContent { role: None, parts: system_parts })
        };

        let gemini_req = GeminiRequest {
            contents,
            system_instruction,
        };

        let resp = self
            .client
            .post(&url)
            .json(&gemini_req)
            .send()
            .await
            .map_err(|e| LlmError::Transport(e.to_string()))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let err_text = resp.text().await.unwrap_or_default();
            return Err(LlmError::Provider(format!(
                "Gemini error ({}): {}",
                status,
                err_text
            )));
        }

        let stream = resp.bytes_stream().map(|item| {
            match item {
                Ok(bytes) => {
                    let text = String::from_utf8_lossy(&bytes);
                    if let Ok(responses) = serde_json::from_str::<Vec<GeminiResponse>>(&text) {
                        let mut content = String::new();
                        for r in responses {
                            for cand in r.candidates {
                                for part in cand.content.parts {
                                    content.push_str(&part.text);
                                }
                            }
                        }
                        Ok(StreamChunk::content(content))
                    } else {
                        Ok(StreamChunk::content(String::new()))
                    }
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
        Ok(vec![
            "gemini-1.5-flash".to_string(),
            "gemini-1.5-pro".to_string(),
            "gemini-2.0-flash-exp".to_string(),
        ])
    }

    async fn list_models_detailed(&self) -> Result<Vec<ModelInfo>, LlmError> {
        Ok(vec![
            ModelInfo { name: "gemini-1.5-flash".to_string(), context_length: Some(1000000) },
            ModelInfo { name: "gemini-1.5-pro".to_string(), context_length: Some(2000000) },
            ModelInfo { name: "gemini-2.0-flash-exp".to_string(), context_length: Some(1000000) },
        ])
    }

    fn get_context_limit(&self) -> usize {
        if self.model.contains("pro") {
            2000000
        } else {
            1000000
        }
    }
}
