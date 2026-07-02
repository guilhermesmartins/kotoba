#[cfg(target_os = "windows")]
mod dxgi;
mod hash_based;

#[cfg(target_os = "windows")]
pub use dxgi::DxgiChangeDetector;
pub use hash_based::{HashChangeConfig, HashChangeDetector};
