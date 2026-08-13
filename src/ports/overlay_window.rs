use async_trait::async_trait;

use crate::domain::overlay_frame::OverlayFrame;

#[derive(Debug, Clone, thiserror::Error)]
pub enum OverlayError {
    #[error("GPU surface error: {0}")]
    Surface(String),
    #[error("texture upload failed: {0}")]
    TextureUpload(String),
    #[error("event loop closed")]
    EventLoopClosed,
    #[error("session in invalid state")]
    InvalidState,
}

#[async_trait]
pub trait OverlayHidden: Send {
    /// A second handle to the same overlay. `OverlaySession` parks one of
    /// these before awaiting a transition, so a transition that is cancelled
    /// mid-await — the reveal being replaced by a newer line — leaves the
    /// session holding a usable handle instead of nothing.
    fn duplicate(&self) -> Box<dyn OverlayHidden>;

    async fn show(
        self: Box<Self>,
        frame: OverlayFrame,
    ) -> Result<Box<dyn OverlayVisible>, OverlayError>;
}

#[async_trait]
pub trait OverlayVisible: Send {
    fn duplicate(&self) -> Box<dyn OverlayVisible>;
    async fn update(&mut self, frame: OverlayFrame) -> Result<(), OverlayError>;
    async fn hide(self: Box<Self>) -> Result<Box<dyn OverlayHidden>, OverlayError>;
}

enum OverlayHandle {
    Hidden(Box<dyn OverlayHidden>),
    Visible(Box<dyn OverlayVisible>),
}

pub struct OverlaySession {
    state: Option<OverlayHandle>,
}

impl std::fmt::Debug for OverlaySession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.state {
            Some(OverlayHandle::Hidden(_)) => f.write_str("OverlaySession::Hidden"),
            Some(OverlayHandle::Visible(_)) => f.write_str("OverlaySession::Visible"),
            None => f.write_str("OverlaySession::Empty"),
        }
    }
}

impl OverlaySession {
    pub fn new(hidden: Box<dyn OverlayHidden>) -> Self {
        Self {
            state: Some(OverlayHandle::Hidden(hidden)),
        }
    }

    pub async fn show_or_update(&mut self, frame: OverlayFrame) -> Result<(), OverlayError> {
        let taken = self.state.take().ok_or(OverlayError::InvalidState)?;
        match taken {
            OverlayHandle::Hidden(h) => {
                self.state = Some(OverlayHandle::Hidden(h.duplicate()));
                let visible = h.show(frame).await?;
                self.state = Some(OverlayHandle::Visible(visible));
            }
            OverlayHandle::Visible(mut v) => {
                self.state = Some(OverlayHandle::Visible(v.duplicate()));
                v.update(frame).await?;
                self.state = Some(OverlayHandle::Visible(v));
            }
        }
        Ok(())
    }

    pub async fn hide(&mut self) -> Result<(), OverlayError> {
        let taken = self.state.take().ok_or(OverlayError::InvalidState)?;
        match taken {
            OverlayHandle::Visible(v) => {
                self.state = Some(OverlayHandle::Visible(v.duplicate()));
                let hidden = v.hide().await?;
                self.state = Some(OverlayHandle::Hidden(hidden));
            }
            OverlayHandle::Hidden(h) => {
                self.state = Some(OverlayHandle::Hidden(h));
            }
        }
        Ok(())
    }

    pub fn is_visible(&self) -> bool {
        matches!(self.state, Some(OverlayHandle::Visible(_)))
    }
}
