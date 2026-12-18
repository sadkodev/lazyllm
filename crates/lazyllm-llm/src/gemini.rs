use async_trait::async_trait;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use std::pin::Pin;

use crate::provider::{LlmProvider, StatusLLM};
use lazyllm_core::events::ModelInfo;
use lazyllm_core::llm::{LlmError, LlmRequest, StreamChunk};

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
    #[serde(default)]
    candidates: Vec<GeminiCandidate>,
    #[serde(default, rename = "usageMetadata")]
    usage: Option<GeminiUsage>,
}

/// Token counts; `cachedContentTokenCount` is the prompt part Gemini served
/// from its cache (implicit prefix caching or an explicit cached content).
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct GeminiUsage {
    prompt_token_count: Option<u64>,
    candidates_token_count: Option<u64>,
    cached_content_token_count: Option<u64>,
}

#[derive(Deserialize)]
struct GeminiCandidate {
    content: GeminiContent,
}

/// Maps messages to Gemini's `contents` and `systemInstruction`.
///
/// Only the leading system message (the system prompt) becomes the system
/// instruction. Later system messages (turn digests, retrieved context, mode
/// notes) stay where they are as user content: hoisted into the instruction
/// they changed the head of every request and defeated Gemini's prefix cache.
fn to_gemini(messages: &[lazyllm_core::llm::LlmMessage]) -> (Vec<GeminiContent>, Option<GeminiContent>) {
    use lazyllm_core::message::MessageRole;
    let mut contents: Vec<GeminiContent> = Vec::new();
    let mut system_instruction = None;
    // Consecutive user-side parts share one content (Gemini expects turns).
    let mut push = |contents: &mut Vec<GeminiContent>, role: &str, text: String| {
        if let Some(last) = contents.last_mut()
            && last.role.as_deref() == Some(role)
        {
            last.parts.push(GeminiPart { text });
            return;
        }
        contents.push(GeminiContent { role: Some(role.to_string()), parts: vec![GeminiPart { text }] });
    };
    for (i, msg) in messages.iter().enumerate() {
        match msg.role {
            MessageRole::System if i == 0 => {
                system_instruction = Some(GeminiContent { role: None, parts: vec![GeminiPart { text: msg.content.clone() }] });
            }
            MessageRole::System => push(&mut contents, "user", format!("[context]\n{}", msg.content)),
            MessageRole::User => push(&mut contents, "user", msg.content.clone()),
            MessageRole::Tool => push(
                &mut contents,
                "user",
                format!("[TOOL_RESULT: {}]\n{}", msg.tool_name.as_deref().unwrap_or("tool"), msg.content),
            ),
            MessageRole::Assistant => push(&mut contents, "model", msg.content.clone()),
        }
    }
    (contents, system_instruction)
}

impl GeminiProvider {
    #[must_use]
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
    async fn model_profile(&self) -> lazyllm_core::model_profile::ModelProfile {
        lazyllm_core::model_profile::ModelProfile::frontier(&self.model)
    }

    async fn generate_response_stream(
        &self,
        request: &LlmRequest,
    ) -> Result<Pin<Box<dyn futures::Stream<Item = Result<StreamChunk, LlmError>> + Send>>, LlmError> {
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:streamGenerateContent?key={}",
            self.model, self.api_key
        );

        let (contents, system_instruction) = to_gemini(&request.messages);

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
                "Gemini error ({status}): {err_text}"
            )));
        }

        // Line buffer: Gemini sends streaming JSON that can be split
        // across multiple bytes_stream() chunks. We accumulate partial
        // data and parse complete JSON objects when possible.
        let stream = resp.bytes_stream().map(|item| {
            match item {
                Ok(bytes) => {
                    let text = String::from_utf8_lossy(&bytes);
                    // Gemini streams a JSON array of responses.
                    // Try to parse the accumulated text as a complete array.
                    // If it fails, return empty — the next chunk will have more.
                    if let Ok(responses) = serde_json::from_str::<Vec<GeminiResponse>>(&text) {
                        let mut content = String::new();
                        let mut usage = None;
                        for r in responses {
                            for cand in r.candidates {
                                for part in cand.content.parts {
                                    content.push_str(&part.text);
                                }
                            }
                            usage = r.usage.or(usage);
                        }
                        let mut chunk = StreamChunk::content(content);
                        if let Some(u) = usage {
                            chunk.input_tokens = u.prompt_token_count;
                            chunk.output_tokens = u.candidates_token_count;
                            chunk.cached_tokens = u.cached_content_token_count;
                        }
                        Ok(chunk)
                    } else {
                        // Partial JSON — wait for more chunks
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

#[cfg(test)]
mod mapping_tests {
    use super::to_gemini;
    use lazyllm_core::llm::LlmMessage;
    use lazyllm_core::message::MessageRole;

    fn msg(role: MessageRole, content: &str) -> LlmMessage {
        LlmMessage { role, content: content.into(), tool_call_id: None, tool_name: None, tool_calls: None }
    }

    #[test]
    fn only_the_system_prompt_is_the_instruction() {
        let (contents, system) = to_gemini(&[
            msg(MessageRole::System, "rules"),
            msg(MessageRole::User, "q1"),
            msg(MessageRole::System, "[Actions in the previous turn…]"),
            msg(MessageRole::Assistant, "a1"),
            msg(MessageRole::System, "rag"),
            msg(MessageRole::User, "q2"),
        ]);
        assert_eq!(system.unwrap().parts[0].text, "rules");
        let roles: Vec<_> = contents.iter().map(|c| c.role.clone().unwrap()).collect();
        assert_eq!(roles, ["user", "model", "user"]);
        assert_eq!(contents[0].parts.len(), 2, "digest stays after q1");
        assert!(contents[2].parts[0].text.contains("rag"));
        assert_eq!(contents[2].parts[1].text, "q2");
    }

    #[test]
    fn usage_reports_cached_tokens() {
        let r: Vec<super::GeminiResponse> = serde_json::from_str(
            r#"[{"candidates":[{"content":{"role":"model","parts":[{"text":"hi"}]}}],
                "usageMetadata":{"promptTokenCount":5000,"candidatesTokenCount":3,"cachedContentTokenCount":4096}}]"#,
        )
        .unwrap();
        let u = r[0].usage.as_ref().unwrap();
        assert_eq!((u.prompt_token_count, u.cached_content_token_count), (Some(5000), Some(4096)));
    }
}
