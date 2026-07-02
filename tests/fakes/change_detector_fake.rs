use std::sync::Mutex;

use async_trait::async_trait;
use kotoba::ports::change_detector::{ChangeDetector, ChangeError, ChangeOutcome};

#[derive(Debug, Default)]
pub struct FakeChangeDetector {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    queue: Vec<ChangeOutcome>,
    call_count: usize,
}

impl FakeChangeDetector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enqueue_no_change(&self) {
        let mut s = self
            .state
            .lock()
            .expect("fake change detector mutex poisoned");
        s.queue.push(ChangeOutcome::NoChange);
    }

    pub fn enqueue_changed(&self) {
        let mut s = self
            .state
            .lock()
            .expect("fake change detector mutex poisoned");
        s.queue.push(ChangeOutcome::Changed);
    }

    pub fn call_count(&self) -> usize {
        self.state
            .lock()
            .expect("fake change detector mutex poisoned")
            .call_count
    }
}

#[async_trait]
impl ChangeDetector for FakeChangeDetector {
    async fn poll(&self) -> Result<ChangeOutcome, ChangeError> {
        let mut s = self
            .state
            .lock()
            .expect("fake change detector mutex poisoned");
        s.call_count += 1;
        if s.queue.is_empty() {
            return Ok(ChangeOutcome::NoChange);
        }
        Ok(s.queue.remove(0))
    }
}
