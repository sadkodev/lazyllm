use futures::future::join_all;
use lazyllm_core::llm::LlmMessage;
use lazyllm_core::message::MessageRole;

/// A pipeline operation that transforms messages.
///
/// Pipelines can be composed with `chain`, `parallel`, and `branch`
/// combinators (inspired by Rig's Op trait).
#[async_trait::async_trait]
pub trait PipelineOp: Send + Sync {
    /// Process input messages and produce output messages.
    async fn process(&self, messages: Vec<LlmMessage>) -> Result<Vec<LlmMessage>, PipelineError>;
}

#[derive(Debug, thiserror::Error)]
pub enum PipelineError {
    #[error("Pipeline operation failed: {0}")]
    OperationFailed(String),
    #[error("Branch condition returned no path")]
    NoBranchMatch,
}

/// Chain two pipeline ops sequentially.
pub struct Chain<A: PipelineOp, B: PipelineOp> {
    a: A,
    b: B,
}

#[async_trait::async_trait]
impl<A: PipelineOp, B: PipelineOp> PipelineOp for Chain<A, B> {
    async fn process(&self, messages: Vec<LlmMessage>) -> Result<Vec<LlmMessage>, PipelineError> {
        let intermediate = self.a.process(messages).await?;
        self.b.process(intermediate).await
    }
}

/// Run multiple pipeline ops in parallel and merge results.
pub struct Parallel {
    ops: Vec<Box<dyn PipelineOp>>,
}

#[async_trait::async_trait]
impl PipelineOp for Parallel {
    async fn process(&self, messages: Vec<LlmMessage>) -> Result<Vec<LlmMessage>, PipelineError> {
        let futures: Vec<_> = self.ops.iter().map(|op| op.process(messages.clone())).collect();
        let results = join_all(futures).await;
        let mut merged = messages;
        for result in results {
            let output = result.map_err(|e| PipelineError::OperationFailed(e.to_string()))?;
            merged.extend(output);
        }
        Ok(merged)
    }
}

/// Conditionally route messages through one of two pipeline paths.
pub struct Branch<A: PipelineOp, B: PipelineOp, F: Fn(&[LlmMessage]) -> bool + Send + Sync> {
    condition: F,
    if_true: A,
    if_false: B,
}

#[async_trait::async_trait]
impl<A: PipelineOp, B: PipelineOp, F: Fn(&[LlmMessage]) -> bool + Send + Sync> PipelineOp
    for Branch<A, B, F>
{
    async fn process(&self, messages: Vec<LlmMessage>) -> Result<Vec<LlmMessage>, PipelineError> {
        if (self.condition)(&messages) {
            self.if_true.process(messages).await
        } else {
            self.if_false.process(messages).await
        }
    }
}

/// A no-op pipeline stage — passes messages through unchanged.
pub struct Identity;

#[async_trait::async_trait]
impl PipelineOp for Identity {
    async fn process(&self, messages: Vec<LlmMessage>) -> Result<Vec<LlmMessage>, PipelineError> {
        Ok(messages)
    }
}

/// Builder-style combinators for pipeline construction.
pub trait PipelineExt: PipelineOp + Sized {
    fn chain<B: PipelineOp>(self, other: B) -> Chain<Self, B> {
        Chain { a: self, b: other }
    }
    fn branch<B: PipelineOp, F: Fn(&[LlmMessage]) -> bool + Send + Sync>(
        self,
        condition: F,
        other: B,
    ) -> Branch<Self, B, F> {
        Branch { condition, if_true: self, if_false: other }
    }
}

impl<T: PipelineOp> PipelineExt for T {}

/// Combine multiple ops into a parallel stage.
#[must_use]
pub fn parallel(ops: Vec<Box<dyn PipelineOp>>) -> Parallel {
    Parallel { ops }
}

/// Extract the last user message from the pipeline messages.
#[must_use]
pub fn last_user_message(messages: &[LlmMessage]) -> Option<&str> {
    messages.iter()
        .rev()
        .find(|m| m.role == MessageRole::User)
        .map(|m| m.content.as_str())
}

/// Extract the last assistant message.
#[must_use]
pub fn last_assistant_message(messages: &[LlmMessage]) -> Option<&str> {
    messages.iter()
        .rev()
        .find(|m| m.role == MessageRole::Assistant)
        .map(|m| m.content.as_str())
}
