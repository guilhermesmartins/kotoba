mod app;
mod command;
mod gpu;
#[cfg(target_os = "macos")]
mod platform_macos;
#[cfg(feature = "settings-ui")]
mod tray;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use tokio::sync::oneshot;
use winit::event_loop::{EventLoop, EventLoopProxy};

use crate::domain::monitor::MonitorSelection;
use crate::domain::overlay_frame::OverlayFrame;
use crate::ports::overlay_window::{OverlayError, OverlayHidden, OverlayVisible};

pub use app::{App, AppEvent, BAND_HEIGHT_RATIO};
pub use command::OverlayCommand;
#[cfg(feature = "settings-ui")]
pub use tray::open_settings_window;

#[cfg(target_os = "macos")]
pub fn macos_set_accessory_activation_policy() {
    platform_macos::set_accessory_activation_policy();
}

#[cfg(target_os = "macos")]
pub fn macos_set_regular_activation_policy() {
    platform_macos::set_regular_activation_policy();
}

/// The overlay window's actual size in physical pixels, published by the
/// winit side once the window exists. The worker renders the subtitle band
/// at exactly this size — monitor registries report logical points on
/// macOS, which is the wrong unit for the wgpu surface.
#[derive(Debug, Clone, Copy)]
pub struct BandSize {
    pub width: u32,
    pub height: u32,
}

/// State shared between the winit overlay app and the worker.
#[derive(Clone)]
pub struct OverlayShared {
    pub watch_active: Arc<AtomicBool>,
    pub band_size: Arc<OnceLock<BandSize>>,
}

impl OverlayShared {
    pub fn new() -> Self {
        Self {
            watch_active: Arc::new(AtomicBool::new(true)),
            band_size: Arc::new(OnceLock::new()),
        }
    }
}

impl Default for OverlayShared {
    fn default() -> Self {
        Self::new()
    }
}

pub fn launch_blocking<F>(on_ready: F) -> Result<(), OverlayError>
where
    F: FnOnce(Box<dyn OverlayHidden>) + Send + 'static,
{
    launch_blocking_with_monitor(MonitorSelection::Primary, OverlayShared::new(), on_ready)
}

pub fn launch_blocking_with_monitor<F>(
    monitor: MonitorSelection,
    shared: OverlayShared,
    on_ready: F,
) -> Result<(), OverlayError>
where
    F: FnOnce(Box<dyn OverlayHidden>) + Send + 'static,
{
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .map_err(|e| OverlayError::Surface(format!("build event loop: {e}")))?;
    let proxy = event_loop.create_proxy();
    let initial: Box<dyn OverlayHidden> = Box::new(WinitOverlayHidden {
        proxy: proxy.clone(),
    });

    // Must be registered before the event loop runs — this is how tray menu
    // clicks (Settings…, Export to Anki…, Quit) reach `App::user_event`.
    #[cfg(feature = "settings-ui")]
    tray::install_event_forwarding(proxy.clone());

    let worker = std::thread::spawn(move || on_ready(initial));

    let mut app = App::with_monitor(proxy, monitor, shared);
    let result = event_loop
        .run_app(&mut app)
        .map_err(|e| OverlayError::Surface(format!("run_app: {e}")));
    let _ = worker.join();
    result
}

struct WinitOverlayHidden {
    proxy: EventLoopProxy<AppEvent>,
}

struct WinitOverlayVisible {
    proxy: EventLoopProxy<AppEvent>,
}

#[async_trait]
impl OverlayHidden for WinitOverlayHidden {
    fn duplicate(&self) -> Box<dyn OverlayHidden> {
        Box::new(WinitOverlayHidden {
            proxy: self.proxy.clone(),
        })
    }

    async fn show(
        self: Box<Self>,
        frame: OverlayFrame,
    ) -> Result<Box<dyn OverlayVisible>, OverlayError> {
        let (tx, rx) = oneshot::channel();
        self.proxy
            .send_event(AppEvent::Command(OverlayCommand::Show(frame, tx)))
            .map_err(|_| OverlayError::EventLoopClosed)?;
        rx.await.map_err(|_| OverlayError::EventLoopClosed)??;
        Ok(Box::new(WinitOverlayVisible { proxy: self.proxy }))
    }
}

#[async_trait]
impl OverlayVisible for WinitOverlayVisible {
    fn duplicate(&self) -> Box<dyn OverlayVisible> {
        Box::new(WinitOverlayVisible {
            proxy: self.proxy.clone(),
        })
    }

    async fn update(&mut self, frame: OverlayFrame) -> Result<(), OverlayError> {
        let (tx, rx) = oneshot::channel();
        self.proxy
            .send_event(AppEvent::Command(OverlayCommand::Update(frame, tx)))
            .map_err(|_| OverlayError::EventLoopClosed)?;
        rx.await.map_err(|_| OverlayError::EventLoopClosed)?
    }

    async fn hide(self: Box<Self>) -> Result<Box<dyn OverlayHidden>, OverlayError> {
        let (tx, rx) = oneshot::channel();
        self.proxy
            .send_event(AppEvent::Command(OverlayCommand::Hide(tx)))
            .map_err(|_| OverlayError::EventLoopClosed)?;
        rx.await.map_err(|_| OverlayError::EventLoopClosed)??;
        Ok(Box::new(WinitOverlayHidden { proxy: self.proxy }))
    }
}
