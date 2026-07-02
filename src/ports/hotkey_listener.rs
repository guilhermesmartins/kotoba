use async_trait::async_trait;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyEvent {
    TranslateNow,
    ToggleWatch,
    Dismiss,
    CycleRevealSpeed,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum HotkeyError {
    #[error("hotkey already in use: {0}")]
    AlreadyInUse(String),
    #[error("hotkey backend failure: {0}")]
    Backend(String),
}

#[async_trait]
pub trait HotkeyListener: Send + Sync {
    async fn next(&self) -> Option<HotkeyEvent>;
}
