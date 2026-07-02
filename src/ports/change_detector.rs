use async_trait::async_trait;

#[derive(Debug, Clone, thiserror::Error)]
pub enum ChangeError {
    #[error("not supported on this platform")]
    NotSupported,
    #[error("backend: {0}")]
    Backend(String),
    #[error("timeout")]
    Timeout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeOutcome {
    NoChange,
    Changed,
}

#[async_trait]
pub trait ChangeDetector: Send + Sync {
    async fn poll(&self) -> Result<ChangeOutcome, ChangeError>;
}
