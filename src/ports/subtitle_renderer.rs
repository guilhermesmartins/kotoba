use crate::domain::overlay_frame::OverlayFrame;
use crate::domain::subtitle::Subtitle;
use crate::domain::typewriter::RevealProgress;

#[derive(Debug, Clone, thiserror::Error)]
pub enum RenderError {
    #[error("font load failed: {0}")]
    FontLoad(String),
    #[error("internal rendering failure: {0}")]
    Internal(String),
}

pub trait SubtitleRenderer: Send + Sync {
    /// Render the subtitle band. `revealed` caps how many characters of the
    /// dialogue line are drawn (the typewriter effect); speaker and original
    /// text render fully as soon as they are known.
    fn render(
        &self,
        viewport_w: u32,
        viewport_h: u32,
        subtitle: &Subtitle,
        revealed: RevealProgress,
        show_original: bool,
    ) -> Result<OverlayFrame, RenderError>;
}
