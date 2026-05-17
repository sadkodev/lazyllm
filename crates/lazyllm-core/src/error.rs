use thiserror::Error;

pub type Result<T> = std::result::Result<T, LazyError>;

#[derive(Error, Debug)]
pub enum LazyError {
    #[error("config error: {0}")]
    Config(String),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("toml error: {0}")]
    Toml(#[from] toml::de::Error),

    #[error("serialization error: {0}")]
    Serialize(String),

    #[error("parsing error: {0}")]
    Parse(String),

    #[error("llm provider error: {0}")]
    LlmProvider(String),

    #[error("ui error: {0}")]
    Ui(String),

    #[error("internal error: {0}")]
    Internal(String),

    #[error("validation error: {0}")]
    Validation(String),

    #[error("not found: {0}")]
    NotFound(String),
}

impl From<String> for LazyError {
    fn from(s: String) -> Self {
        LazyError::Internal(s)
    }
}
