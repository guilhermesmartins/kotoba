use std::path::{Path, PathBuf};

use async_trait::async_trait;
use image::ImageReader;
use parking_lot::Mutex;

use crate::domain::screenshot::Screenshot;
use crate::ports::screen_capture::{CaptureError, ScreenCapture};

/// In-memory frame the fixture capture hands out to the cascade.
///
/// Constructed via the smart constructor [`FixtureFrame::new`] which validates
/// the bytes can be decoded as an image; downstream code only sees opaque
/// frames whose `width`/`height` are guaranteed to match the encoded image.
#[derive(Debug, Clone)]
pub struct FixtureFrame {
    png_bytes: Vec<u8>,
    width: u32,
    height: u32,
}

impl FixtureFrame {
    pub fn new(png_bytes: Vec<u8>) -> Result<Self, FixtureCaptureError> {
        if png_bytes.is_empty() {
            return Err(FixtureCaptureError::EmptyBytes);
        }
        let cursor = std::io::Cursor::new(&png_bytes);
        let reader = ImageReader::new(cursor)
            .with_guessed_format()
            .map_err(|e| FixtureCaptureError::Decode(format!("format detect: {e}")))?;
        let dims = reader
            .into_dimensions()
            .map_err(|e| FixtureCaptureError::Decode(format!("dimensions: {e}")))?;
        if dims.0 == 0 || dims.1 == 0 {
            return Err(FixtureCaptureError::ZeroDimensions);
        }
        Ok(Self {
            png_bytes,
            width: dims.0,
            height: dims.1,
        })
    }

    pub fn from_path(path: &Path) -> Result<Self, FixtureCaptureError> {
        let bytes = std::fs::read(path)
            .map_err(|e| FixtureCaptureError::Io(format!("read {}: {e}", path.display())))?;
        Self::new(bytes)
    }

    pub fn png_bytes(&self) -> &[u8] {
        &self.png_bytes
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FixtureCaptureError {
    #[error("fixture bytes must not be empty")]
    EmptyBytes,
    #[error("fixture image has zero width or height")]
    ZeroDimensions,
    #[error("fixture image decode failed: {0}")]
    Decode(String),
    #[error("fixture I/O: {0}")]
    Io(String),
    #[error("fixture sequence must contain at least one frame")]
    EmptySequence,
}

/// Adapter that satisfies [`ScreenCapture`] by replaying a fixed sequence of
/// frames from disk (or constructed in memory). Used by the `--self-test-auto-detect`
/// flow to drive the cascade without touching the real display, screen-recording
/// TCC, or any GPU surface.
///
/// On each call to [`capture_primary`] the adapter hands back the next frame in
/// the sequence; once exhausted it repeats the last frame so the cascade can be
/// polled an arbitrary number of times without blowing up.
pub struct FixtureScreenCapture {
    frames: Vec<FixtureFrame>,
    cursor: Mutex<usize>,
}

impl FixtureScreenCapture {
    pub fn new(frames: Vec<FixtureFrame>) -> Result<Self, FixtureCaptureError> {
        if frames.is_empty() {
            return Err(FixtureCaptureError::EmptySequence);
        }
        Ok(Self {
            frames,
            cursor: Mutex::new(0),
        })
    }

    pub fn from_paths(paths: &[PathBuf]) -> Result<Self, FixtureCaptureError> {
        let mut frames = Vec::with_capacity(paths.len());
        for p in paths {
            frames.push(FixtureFrame::from_path(p)?);
        }
        Self::new(frames)
    }

    pub fn served(&self) -> usize {
        *self.cursor.lock()
    }
}

#[async_trait]
impl ScreenCapture for FixtureScreenCapture {
    async fn capture_primary(&self) -> Result<Screenshot, CaptureError> {
        let mut cursor = self.cursor.lock();
        let idx = (*cursor).min(self.frames.len().saturating_sub(1));
        let Some(frame) = self.frames.get(idx) else {
            return Err(CaptureError::Backend(
                "fixture sequence index out of range".into(),
            ));
        };
        *cursor = cursor.saturating_add(1);
        Screenshot::new(frame.png_bytes.clone(), frame.width, frame.height)
            .map_err(|e| CaptureError::Backend(format!("fixture screenshot: {e}")))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use image::{ImageBuffer, ImageFormat, Rgb};

    fn solid_png(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
        let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_pixel(width, height, Rgb(color));
        let mut bytes = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn frame_rejects_empty_bytes() {
        assert!(matches!(
            FixtureFrame::new(vec![]),
            Err(FixtureCaptureError::EmptyBytes)
        ));
    }

    #[test]
    fn frame_rejects_non_image_bytes() {
        assert!(matches!(
            FixtureFrame::new(b"not-a-png".to_vec()),
            Err(FixtureCaptureError::Decode(_))
        ));
    }

    #[test]
    fn frame_round_trips_dimensions() {
        let png = solid_png(64, 32, [200, 100, 50]);
        let frame = FixtureFrame::new(png).unwrap();
        assert_eq!(frame.width(), 64);
        assert_eq!(frame.height(), 32);
    }

    #[test]
    fn capture_rejects_empty_sequence() {
        assert!(matches!(
            FixtureScreenCapture::new(vec![]),
            Err(FixtureCaptureError::EmptySequence)
        ));
    }

    #[tokio::test]
    async fn capture_advances_through_sequence() {
        let f1 = FixtureFrame::new(solid_png(16, 16, [10, 10, 10])).unwrap();
        let f2 = FixtureFrame::new(solid_png(16, 16, [200, 200, 200])).unwrap();
        let cap = FixtureScreenCapture::new(vec![f1.clone(), f2.clone()]).unwrap();

        let s1 = cap.capture_primary().await.unwrap();
        let s2 = cap.capture_primary().await.unwrap();

        assert_eq!(s1.png_bytes(), f1.png_bytes());
        assert_eq!(s2.png_bytes(), f2.png_bytes());
        assert_eq!(cap.served(), 2);
    }

    #[tokio::test]
    async fn capture_repeats_last_frame_when_exhausted() {
        let f1 = FixtureFrame::new(solid_png(16, 16, [10, 10, 10])).unwrap();
        let cap = FixtureScreenCapture::new(vec![f1.clone()]).unwrap();
        cap.capture_primary().await.unwrap();
        let s2 = cap.capture_primary().await.unwrap();
        assert_eq!(s2.png_bytes(), f1.png_bytes());
    }
}
