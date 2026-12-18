//! How much of a model request repeats the previous one, byte for byte.
//!
//! Local runtimes (Ollama, llama.cpp) and most cloud APIs keep the KV cache of
//! the last prompt and only process what follows the longest common prefix.
//! Anything that changes early in the prompt (a system message rebuilt with
//! fresh data, an old tool result rewritten) forces the whole rest to be
//! processed again, which is the "waiting" before the first token. This meter
//! makes that visible: it compares each request with the previous one sent
//! for the same model.

use crate::llm::LlmMessage;
use crate::message::MessageRole;

/// Result of comparing a request with the previous one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PromptReuse {
    /// Bytes at the start of the request identical to the previous request.
    pub reused: usize,
    /// Bytes of the whole request.
    pub total: usize,
    /// Index of the first message that differs (`None`: the new request only
    /// appends to the previous one).
    pub changed_at: Option<usize>,
}

impl PromptReuse {
    #[must_use]
    pub fn percent(&self) -> u8 {
        if self.total == 0 {
            return 100;
        }
        u8::try_from(self.reused * 100 / self.total).unwrap_or(100)
    }
}

/// Remembers the last request (flattened) to measure the next one.
#[derive(Debug, Default)]
pub struct PrefixMeter {
    model: String,
    last: String,
}

impl PrefixMeter {
    /// Compares `messages` with the previous request for `model` and keeps
    /// them as the new reference. `None` for the first request of a model.
    pub fn measure(&mut self, model: &str, messages: &[LlmMessage]) -> Option<PromptReuse> {
        let (flat, ends) = flatten(messages);
        let result = if self.model == model && !self.last.is_empty() {
            let reused = common_prefix(&self.last, &flat);
            let changed_at = if reused >= self.last.len() {
                None
            } else {
                // The message the first differing byte falls in.
                Some(ends.iter().position(|&end| reused < end).unwrap_or(messages.len()))
            };
            Some(PromptReuse { reused, total: flat.len(), changed_at })
        } else {
            None
        };
        self.model = model.to_string();
        self.last = flat;
        result
    }

    /// Forget the reference (e.g. the chat was switched or cleared).
    pub fn reset(&mut self) {
        self.last.clear();
    }
}

/// The request as one string, roughly as a chat template renders it, plus the
/// end offset of each message.
fn flatten(messages: &[LlmMessage]) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(messages.iter().map(|m| m.content.len() + 16).sum());
    let mut ends = Vec::with_capacity(messages.len());
    for m in messages {
        out.push_str(match m.role {
            MessageRole::System => "<system>",
            MessageRole::User => "<user>",
            MessageRole::Assistant => "<assistant>",
            MessageRole::Tool => "<tool>",
        });
        out.push_str(&m.content);
        if let Some(calls) = &m.tool_calls {
            for c in calls {
                out.push_str("<call>");
                out.push_str(&c.name);
                out.push_str(&c.arguments.to_string());
            }
        }
        if let Some(id) = &m.tool_call_id {
            out.push_str("<id>");
            out.push_str(id);
        }
        out.push('\u{1}');
        ends.push(out.len());
    }
    (out, ends)
}

fn common_prefix(a: &str, b: &str) -> usize {
    a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(role: MessageRole, content: &str) -> LlmMessage {
        LlmMessage { role, content: content.into(), tool_call_id: None, tool_name: None, tool_calls: None }
    }

    #[test]
    fn appending_reuses_everything_before() {
        let mut meter = PrefixMeter::default();
        let first = vec![msg(MessageRole::System, "rules"), msg(MessageRole::User, "hi")];
        assert_eq!(meter.measure("m", &first), None);
        let mut second = first.clone();
        second.push(msg(MessageRole::Assistant, "hello"));
        let reuse = meter.measure("m", &second).unwrap();
        assert_eq!(reuse.changed_at, None);
        assert!(reuse.percent() > 50 && reuse.percent() < 100, "{reuse:?}");
    }

    #[test]
    fn a_changed_system_message_invalidates_the_rest() {
        let mut meter = PrefixMeter::default();
        let history = "long history ".repeat(100);
        meter.measure("m", &[msg(MessageRole::System, "rules"), msg(MessageRole::User, &history)]);
        let reuse = meter
            .measure("m", &[msg(MessageRole::System, "rules + rag"), msg(MessageRole::User, &history)])
            .unwrap();
        assert_eq!(reuse.changed_at, Some(0));
        assert!(reuse.percent() < 5, "{reuse:?}");
    }

    #[test]
    fn rewriting_an_old_message_is_located() {
        let mut meter = PrefixMeter::default();
        let a = vec![msg(MessageRole::System, "s"), msg(MessageRole::Tool, "big output"), msg(MessageRole::User, "q")];
        meter.measure("m", &a);
        let mut b = a.clone();
        b[1].content = "big… [truncated]".into();
        assert_eq!(meter.measure("m", &b).unwrap().changed_at, Some(1));
    }

    #[test]
    fn another_model_starts_over() {
        let mut meter = PrefixMeter::default();
        let a = vec![msg(MessageRole::User, "q")];
        meter.measure("m1", &a);
        assert_eq!(meter.measure("m2", &a), None);
        assert!(meter.measure("m2", &a).is_some());
    }
}
