use crate::ports::overlay_window::{OverlayError, OverlaySession};

pub struct Dismiss;

impl Dismiss {
    pub async fn run(session: &mut OverlaySession) -> Result<(), OverlayError> {
        session.hide().await
    }
}
