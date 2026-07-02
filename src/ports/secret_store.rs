use crate::domain::provider::{ApiKey, SecretRef};

#[derive(Debug, Clone, thiserror::Error)]
pub enum SecretError {
    #[error("secret store unavailable: {0}")]
    Unavailable(String),
    #[error("secret backend failure: {0}")]
    Backend(String),
}

pub trait SecretStore: Send + Sync {
    fn get(&self, key: &SecretRef) -> Result<Option<ApiKey>, SecretError>;
    fn set(&self, key: &SecretRef, value: &ApiKey) -> Result<(), SecretError>;
    fn delete(&self, key: &SecretRef) -> Result<(), SecretError>;
}
