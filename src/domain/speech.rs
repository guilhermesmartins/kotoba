use crate::domain::error::DomainError;

/// Synthesized speech for one piece of text, as encoded audio bytes (MP3 from
/// the OpenAI speech endpoint). Non-empty by construction — an empty clip is
/// a failed synthesis, not a silent one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioClip(Vec<u8>);

impl AudioClip {
    pub fn new(bytes: Vec<u8>) -> Result<Self, DomainError> {
        if bytes.is_empty() {
            return Err(DomainError::EmptyAudioClip);
        }
        Ok(Self(bytes))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn accepts_non_empty_bytes() {
        let clip = AudioClip::new(vec![1, 2, 3]).unwrap();
        assert_eq!(clip.bytes(), &[1, 2, 3]);
    }

    #[test]
    fn rejects_empty_bytes() {
        assert_eq!(AudioClip::new(vec![]), Err(DomainError::EmptyAudioClip));
    }
}
