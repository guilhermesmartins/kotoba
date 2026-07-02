use std::sync::Mutex;

use async_trait::async_trait;
use kotoba::domain::screenshot::Screenshot;
use kotoba::ports::screen_capture::{CaptureError, ScreenCapture};

#[derive(Debug, Default)]
pub struct FakeScreenCapture {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    template: Option<TemplateResponse>,
    call_count: usize,
}

#[derive(Debug, Clone)]
enum TemplateResponse {
    Ok {
        seed_bytes: Vec<u8>,
        width: u32,
        height: u32,
    },
    Err(CaptureError),
}

impl FakeScreenCapture {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn returns_ok(&self, seed_bytes: Vec<u8>, width: u32, height: u32) {
        let mut s = self.state.lock().expect("fake capture mutex poisoned");
        s.template = Some(TemplateResponse::Ok {
            seed_bytes,
            width,
            height,
        });
    }

    pub fn returns_err(&self, err: CaptureError) {
        let mut s = self.state.lock().expect("fake capture mutex poisoned");
        s.template = Some(TemplateResponse::Err(err));
    }

    pub fn call_count(&self) -> usize {
        let s = self.state.lock().expect("fake capture mutex poisoned");
        s.call_count
    }
}

#[async_trait]
impl ScreenCapture for FakeScreenCapture {
    async fn capture_primary(&self) -> Result<Screenshot, CaptureError> {
        let mut s = self.state.lock().expect("fake capture mutex poisoned");
        s.call_count += 1;
        let sequence = s.call_count;
        let template = s
            .template
            .clone()
            .ok_or_else(|| CaptureError::Backend("no response configured".into()))?;
        match template {
            TemplateResponse::Err(e) => Err(e),
            TemplateResponse::Ok {
                mut seed_bytes,
                width,
                height,
            } => {
                seed_bytes.extend_from_slice(&sequence.to_le_bytes());
                Screenshot::new(seed_bytes, width, height)
                    .map_err(|e| CaptureError::Backend(format!("test setup: {e}")))
            }
        }
    }
}
