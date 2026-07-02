pub mod api_key;
pub mod capture_fixture;
#[cfg(all(target_os = "linux", feature = "wayland"))]
pub mod capture_wayland;
pub mod capture_xcap;
pub mod change_detector;
pub mod game_context_active_win;
pub mod glossary_fs;
pub mod hotkey_global;
#[cfg(all(target_os = "linux", feature = "wayland"))]
pub mod hotkey_wayland;
#[cfg(target_os = "linux")]
pub mod linux_session;
pub mod llm;
pub mod monitor_xcap;
pub mod ocr;
pub mod overlay_window;
pub mod phash_hasher;
pub mod secret_keyring;
pub mod settings_fs;
pub mod settings_ui;
pub mod subtitle;
