use crate::domain::game_context::GameContext;

#[derive(Debug, Clone, thiserror::Error)]
pub enum GameContextError {
    #[error("probe backend failure: {0}")]
    Backend(String),
}

pub trait GameContextProbe: Send + Sync {
    /// `Ok(None)` means the platform cannot tell what is focused (e.g.
    /// Wayland) — callers degrade gracefully to a context-free prompt.
    fn current(&self) -> Result<Option<GameContext>, GameContextError>;
}
