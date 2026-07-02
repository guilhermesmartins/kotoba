use async_trait::async_trait;

use crate::domain::error::DomainError;
use crate::domain::settings::Settings;

#[derive(Debug, Clone, thiserror::Error)]
pub enum SettingsError {
    #[error("I/O error: {0}")]
    Io(String),
    #[error("JSON decode failed: {0}")]
    Decode(String),
    #[error("validation failed: {0}")]
    Validation(#[from] DomainError),
    #[error("config directory not found")]
    NoConfigDir,
}

#[async_trait]
pub trait SettingsStore: Send + Sync {
    async fn load(&self) -> Result<Settings, SettingsError>;
    async fn save(&self, settings: &Settings) -> Result<(), SettingsError>;
}
