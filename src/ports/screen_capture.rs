use async_trait::async_trait;

use crate::domain::screenshot::Screenshot;

#[derive(Debug, Clone, thiserror::Error)]
pub enum CaptureError {
    #[error("no display available")]
    NoDisplay,
    #[error("screen recording permission denied")]
    PermissionDenied,
    #[error("capture backend failure: {0}")]
    Backend(String),
    #[error("capture device error: {0}")]
    Device(String),
}

#[async_trait]
pub trait ScreenCapture: Send + Sync {
    /// Capture the configured monitor. Implementations are bound to a single
    /// monitor at construction time; selecting a different monitor requires
    /// reconstructing the adapter through the composition root.
    async fn capture_primary(&self) -> Result<Screenshot, CaptureError>;
}
