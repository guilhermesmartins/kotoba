use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kotoba::domain::overlay_frame::OverlayFrame;
use kotoba::ports::overlay_window::{OverlayError, OverlayHidden, OverlayVisible};

#[derive(Debug, Default)]
pub struct OverlayCallLog {
    pub shows: Vec<OverlayFrame>,
    pub updates: Vec<OverlayFrame>,
    pub hides: usize,
}

/// Makes `show` suspend so a scenario can cancel the reveal while the
/// session is mid-await — the shape that loses the handle.
#[derive(Debug, Default)]
pub struct OverlayDelays {
    show_ms: AtomicU64,
}

impl OverlayDelays {
    pub fn set_show_ms(&self, ms: u64) {
        self.show_ms.store(ms, Ordering::Relaxed);
    }

    pub fn show_ms(&self) -> u64 {
        self.show_ms.load(Ordering::Relaxed)
    }

    async fn wait_show(&self) {
        let ms = self.show_ms.load(Ordering::Relaxed);
        if ms > 0 {
            tokio::time::sleep(Duration::from_millis(ms)).await;
        }
    }
}

pub fn new_handle() -> (
    Box<dyn OverlayHidden>,
    Arc<Mutex<OverlayCallLog>>,
    Arc<OverlayDelays>,
) {
    let log = Arc::new(Mutex::new(OverlayCallLog::default()));
    let delays = Arc::new(OverlayDelays::default());
    let hidden: Box<dyn OverlayHidden> = Box::new(FakeOverlayHidden {
        log: Arc::clone(&log),
        delays: Arc::clone(&delays),
    });
    (hidden, log, delays)
}

struct FakeOverlayHidden {
    log: Arc<Mutex<OverlayCallLog>>,
    delays: Arc<OverlayDelays>,
}

struct FakeOverlayVisible {
    log: Arc<Mutex<OverlayCallLog>>,
    delays: Arc<OverlayDelays>,
}

#[async_trait]
impl OverlayHidden for FakeOverlayHidden {
    fn duplicate(&self) -> Box<dyn OverlayHidden> {
        Box::new(FakeOverlayHidden {
            log: Arc::clone(&self.log),
            delays: Arc::clone(&self.delays),
        })
    }

    async fn show(
        self: Box<Self>,
        frame: OverlayFrame,
    ) -> Result<Box<dyn OverlayVisible>, OverlayError> {
        self.delays.wait_show().await;
        {
            let mut log = self.log.lock().expect("fake overlay mutex poisoned");
            log.shows.push(frame);
        }
        Ok(Box::new(FakeOverlayVisible {
            log: self.log,
            delays: self.delays,
        }))
    }
}

#[async_trait]
impl OverlayVisible for FakeOverlayVisible {
    fn duplicate(&self) -> Box<dyn OverlayVisible> {
        Box::new(FakeOverlayVisible {
            log: Arc::clone(&self.log),
            delays: Arc::clone(&self.delays),
        })
    }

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
        Ok(Box::new(FakeOverlayHidden {
            log: self.log,
            delays: self.delays,
        }))
    }
}
