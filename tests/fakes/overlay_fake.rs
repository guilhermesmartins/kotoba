use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kotoba::domain::overlay_frame::OverlayFrame;
use kotoba::ports::overlay_window::{OverlayError, OverlayHidden, OverlayVisible};

#[derive(Debug, Default)]
pub struct OverlayCallLog {
    pub shows: Vec<OverlayFrame>,
    pub updates: Vec<OverlayFrame>,
    pub hides: usize,
}

pub fn new_handle() -> (Box<dyn OverlayHidden>, Arc<Mutex<OverlayCallLog>>) {
    let log = Arc::new(Mutex::new(OverlayCallLog::default()));
    let hidden: Box<dyn OverlayHidden> = Box::new(FakeOverlayHidden {
        log: Arc::clone(&log),
    });
    (hidden, log)
}

struct FakeOverlayHidden {
    log: Arc<Mutex<OverlayCallLog>>,
}

struct FakeOverlayVisible {
    log: Arc<Mutex<OverlayCallLog>>,
}

#[async_trait]
impl OverlayHidden for FakeOverlayHidden {
    async fn show(
        self: Box<Self>,
        frame: OverlayFrame,
    ) -> Result<Box<dyn OverlayVisible>, OverlayError> {
        {
            let mut log = self.log.lock().expect("fake overlay mutex poisoned");
            log.shows.push(frame);
        }
        Ok(Box::new(FakeOverlayVisible { log: self.log }))
    }
}

#[async_trait]
impl OverlayVisible for FakeOverlayVisible {
    async fn update(&mut self, frame: OverlayFrame) -> Result<(), OverlayError> {
        let mut log = self.log.lock().expect("fake overlay mutex poisoned");
        log.updates.push(frame);
        Ok(())
    }

    async fn hide(self: Box<Self>) -> Result<Box<dyn OverlayHidden>, OverlayError> {
        {
            let mut log = self.log.lock().expect("fake overlay mutex poisoned");
            log.hides += 1;
        }
        Ok(Box::new(FakeOverlayHidden { log: self.log }))
    }
}
