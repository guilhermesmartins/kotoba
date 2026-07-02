use async_trait::async_trait;

use crate::domain::error::DomainError;
use crate::domain::glossary::Glossary;

#[derive(Debug, Clone, thiserror::Error)]
pub enum GlossaryError {
    #[error("I/O: {0}")]
    Io(String),
    #[error("decode: {0}")]
    Decode(String),
    #[error("validation: {0}")]
    Validation(#[from] DomainError),
}

#[async_trait]
pub trait GlossaryStore: Send + Sync {
    async fn load(&self) -> Result<Glossary, GlossaryError>;
    async fn save(&self, glossary: &Glossary) -> Result<(), GlossaryError>;
}
