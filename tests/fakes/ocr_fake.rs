use std::sync::Mutex;

use async_trait::async_trait;
use kotoba::ports::on_device_ocr::{OnDeviceOcr, OnDeviceOcrError};

#[derive(Debug, Default)]
pub struct FakeOcr {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    queue: Vec<Result<String, OnDeviceOcrError>>,
    call_count: usize,
}

impl FakeOcr {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enqueue_text(&self, text: &str) {
        let mut s = self.state.lock().expect("fake ocr mutex poisoned");
        s.queue.push(Ok(text.to_owned()));
    }

    pub fn call_count(&self) -> usize {
        self.state
            .lock()
            .expect("fake ocr mutex poisoned")
            .call_count
    }
}

#[async_trait]
impl OnDeviceOcr for FakeOcr {
    async fn recognize(&self, _png_bytes: &[u8]) -> Result<String, OnDeviceOcrError> {
        let mut s = self.state.lock().expect("fake ocr mutex poisoned");
        s.call_count += 1;
        if s.queue.is_empty() {
            return Ok(String::new());
        }
        s.queue.remove(0)
    }
}
