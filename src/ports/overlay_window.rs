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
    async fn show(
        self: Box<Self>,
        frame: OverlayFrame,
    ) -> Result<Box<dyn OverlayVisible>, OverlayError>;
}

#[async_trait]
pub trait OverlayVisible: Send {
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
        let new_state = match taken {
            OverlayHandle::Hidden(h) => OverlayHandle::Visible(h.show(frame).await?),
            OverlayHandle::Visible(mut v) => {
                v.update(frame).await?;
                OverlayHandle::Visible(v)
            }
        };
        self.state = Some(new_state);
        Ok(())
    }

    pub async fn hide(&mut self) -> Result<(), OverlayError> {
        let taken = self.state.take().ok_or(OverlayError::InvalidState)?;
        let new_state = match taken {
            OverlayHandle::Visible(v) => OverlayHandle::Hidden(v.hide().await?),
            OverlayHandle::Hidden(h) => OverlayHandle::Hidden(h),
        };
        self.state = Some(new_state);
        Ok(())
    }

    pub fn is_visible(&self) -> bool {
        matches!(self.state, Some(OverlayHandle::Visible(_)))
    }
}
