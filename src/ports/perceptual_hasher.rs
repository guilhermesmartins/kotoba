#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PerceptualHash(Vec<u8>);

impl PerceptualHash {
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum HashError {
    #[error("image decode failed: {0}")]
    Decode(String),
    #[error("hash backend failure: {0}")]
    Backend(String),
    #[error("hashes have different lengths ({a} vs {b})")]
    LengthMismatch { a: usize, b: usize },
}

pub trait PerceptualHasher: Send + Sync {
    fn hash(&self, png_bytes: &[u8]) -> Result<PerceptualHash, HashError>;
    fn distance(&self, a: &PerceptualHash, b: &PerceptualHash) -> Result<u32, HashError>;
}
