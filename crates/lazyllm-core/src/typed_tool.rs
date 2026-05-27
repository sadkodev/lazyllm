use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

use crate::security::RiskLevel;

/// Generic, type-safe tool trait — inspired by Rig's `Tool` trait.
///
/// Unlike the legacy `Tool` trait (which uses raw `serde_json::Value` for
/// args and output), `TypedTool` uses associated types so that tool
/// implementations can work with compile-time-checked Rust structs.
///
/// Every `TypedTool` automatically implements `ToolDyn` via a blanket impl,
/// enabling dynamic dispatch with JSON-serialized arguments and results.
#[async_trait]
pub trait TypedTool: Send + Sync {
    const NAME: &'static str;

    type Args: for<'a> Deserialize<'a> + Send + Sync;
    type Output: Serialize + Send;
    type Error: std::fmt::Debug + std::fmt::Display + Send + Sync + 'static;

    fn description(&self) -> &str;
    fn risk_level(&self) -> RiskLevel;
    fn input_schema(&self) -> Value;

    async fn execute(
        &self,
        args: Self::Args,
        root_path: &Path,
    ) -> Result<Self::Output, Self::Error>;
}

/// Error type for tool dispatch failures.
#[derive(Debug, thiserror::Error)]
pub enum ToolDynError {
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Tool execution failed: {0}")]
    Execution(String),
}

/// Dynamically-dispatched tool interface.
///
/// `ToolDyn` is the type-safe counterpart of the legacy `dyn Tool` trait.
/// It accepts JSON-encoded arguments and returns JSON-encoded results,
/// delegating serialization/deserialization to the blanket impl.
///
/// This is the Rig `ToolDyn` pattern: every `TypedTool` gets a free
/// `ToolDyn` impl via the blanket implementation below.
#[async_trait]
pub trait ToolDyn: Send + Sync {
    fn name(&self) -> String;
    fn description(&self) -> &str;
    fn risk_level(&self) -> RiskLevel;
    fn input_schema(&self) -> Value;
    async fn call(&self, args_json: &str, root_path: &Path) -> Result<String, ToolDynError>;
}

/// Blanket implementation: every TypedTool is automatically a ToolDyn.
///
/// Pattern borrowed from Rig: the `call` method deserializes JSON args,
/// calls the typed tool, and serializes the result back to JSON.
/// It also handles the `null → {}` normalization for optional-args tools
/// (LLMs often emit `null` when all tool arguments are optional).
#[async_trait]
impl<T: TypedTool> ToolDyn for T {
    fn name(&self) -> String {
        T::NAME.to_string()
    }

    fn description(&self) -> &str {
        T::description(self)
    }

    fn risk_level(&self) -> RiskLevel {
        T::risk_level(self)
    }

    fn input_schema(&self) -> Value {
        T::input_schema(self)
    }

    async fn call(&self, args_json: &str, root_path: &Path) -> Result<String, ToolDynError> {
        let args: T::Args = match serde_json::from_str(args_json) {
            Ok(args) => args,
            Err(err) if args_json.trim() == "null" => {
                serde_json::from_str("{}").map_err(|e| ToolDynError::Json(e))?
            }
            Err(err) => return Err(ToolDynError::Json(err)),
        };

        let output = <T as TypedTool>::execute(self, args, root_path)
            .await
            .map_err(|e| ToolDynError::Execution(e.to_string()))?;

        serde_json::to_string(&output).map_err(ToolDynError::Json)
    }
}
