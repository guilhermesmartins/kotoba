#[cfg(target_os = "macos")]
mod apple_vision;
mod paddle_onnx;
#[cfg(target_os = "windows")]
mod win_rt;

#[cfg(target_os = "macos")]
pub use apple_vision::AppleVisionOcr;
pub use paddle_onnx::PaddleOnnxOcr;
#[cfg(feature = "paddle-fallback")]
pub use paddle_onnx::{DemoDetectedQuad, demo_detect_boxes, demo_detect_quads};
#[cfg(target_os = "windows")]
pub use win_rt::WinRtOcr;
