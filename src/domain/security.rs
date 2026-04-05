use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RiskLevel {
    /// Read-only operations (ls, cat, grep)
    Safe,
    /// Common dev tools (cargo build, npm install)
    Low,
    /// Potentially destructive (rm, kill)
    Medium,
    /// Dangerous / Privilege escalation (sudo, curl | bash)
    High,
    /// Forbidden / Irreversible (rm -rf /, mkfs)
    Critical,
}

#[derive(Debug, Error)]
pub enum SecurityError {
    #[error("Security Violation: Path traversal attempted. Target '{0}' is outside of root '{1}'")]
    PathTraversal(String, String),
    
    #[error("Security Violation: Command blocked due to {0:?} risk level")]
    CommandBlocked(RiskLevel),

    #[error("IO Error during security check: {0}")]
    Io(String),
}
