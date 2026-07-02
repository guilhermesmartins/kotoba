use async_trait::async_trait;

#[derive(Debug, Clone, thiserror::Error)]
pub enum OnDeviceOcrError {
    #[error("on-device OCR not available on this platform")]
    NotSupported,
    #[error("requested language not installed on this system: {0}")]
    LanguageNotInstalled(String),
    #[error("OCR backend failure: {0}")]
    Backend(String),
    #[error("image decode failed: {0}")]
    Decode(String),
}

#[async_trait]
pub trait OnDeviceOcr: Send + Sync {
    async fn recognize(&self, png_bytes: &[u8]) -> Result<String, OnDeviceOcrError>;
}
