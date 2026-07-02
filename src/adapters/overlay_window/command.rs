use tokio::sync::oneshot;

use crate::domain::overlay_frame::OverlayFrame;
use crate::ports::overlay_window::OverlayError;

pub enum OverlayCommand {
    Show(OverlayFrame, oneshot::Sender<Result<(), OverlayError>>),
    Update(OverlayFrame, oneshot::Sender<Result<(), OverlayError>>),
    Hide(oneshot::Sender<Result<(), OverlayError>>),
}

impl std::fmt::Debug for OverlayCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Show(frame, _) => write!(f, "Show({}x{})", frame.width(), frame.height()),
            Self::Update(frame, _) => write!(f, "Update({}x{})", frame.width(), frame.height()),
            Self::Hide(_) => f.write_str("Hide"),
        }
    }
}
