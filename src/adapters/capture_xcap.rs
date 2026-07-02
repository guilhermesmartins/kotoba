use async_trait::async_trait;
use image::ImageFormat;

use crate::domain::monitor::MonitorInfo;
use crate::domain::screenshot::Screenshot;
use crate::ports::screen_capture::{CaptureError, ScreenCapture};

pub struct XcapScreenCapture {
    monitor: MonitorInfo,
}

impl XcapScreenCapture {
    pub fn new(monitor: MonitorInfo) -> Self {
        Self { monitor }
    }

    pub fn monitor(&self) -> &MonitorInfo {
        &self.monitor
    }
}

#[async_trait]
impl ScreenCapture for XcapScreenCapture {
    async fn capture_primary(&self) -> Result<Screenshot, CaptureError> {
        let monitors = xcap::Monitor::all()
            .map_err(|e| CaptureError::Backend(format!("monitor enumeration: {e}")))?;
        let matched = monitors.into_iter().find(|m| {
            m.id()
                .map(|id| id == self.monitor.id())
                .unwrap_or(false)
        });
        let monitor = match matched {
            Some(m) => m,
            None => {
                return Err(CaptureError::Device(format!(
                    "monitor id {} ({:?}) no longer connected",
                    self.monitor.id(),
                    self.monitor.name().as_str()
                )));
            }
        };
        let image = monitor
            .capture_image()
            .map_err(|e| classify_capture_error(&e))?;

        let width = image.width();
        let height = image.height();

        let mut png_bytes: Vec<u8> = Vec::new();
        let mut cursor = std::io::Cursor::new(&mut png_bytes);
        image
            .write_to(&mut cursor, ImageFormat::Png)
            .map_err(|e| CaptureError::Backend(format!("encode PNG: {e}")))?;

        Screenshot::new(png_bytes, width, height)
            .map_err(|e| CaptureError::Backend(format!("screenshot: {e}")))
    }
}

fn classify_capture_error(e: &xcap::XCapError) -> CaptureError {
    let s = e.to_string().to_ascii_lowercase();
    if s.contains("permission") || s.contains("denied") || s.contains("access") {
        CaptureError::PermissionDenied
    } else {
        CaptureError::Backend(format!("xcap: {e}"))
    }
}
