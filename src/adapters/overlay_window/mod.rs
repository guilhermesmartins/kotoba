mod app;
mod command;
mod gpu;
#[cfg(target_os = "macos")]
mod platform_macos;

use async_trait::async_trait;
use tokio::sync::oneshot;
use winit::event_loop::{EventLoop, EventLoopProxy};

use crate::domain::monitor::MonitorSelection;
use crate::domain::overlay_frame::OverlayFrame;
use crate::ports::overlay_window::{OverlayError, OverlayHidden, OverlayVisible};

pub use app::{App, AppEvent, BAND_HEIGHT_RATIO};
pub use command::OverlayCommand;

#[cfg(target_os = "macos")]
pub fn macos_set_accessory_activation_policy() {
    platform_macos::set_accessory_activation_policy();
}

pub fn launch_blocking<F>(on_ready: F) -> Result<(), OverlayError>
where
    F: FnOnce(Box<dyn OverlayHidden>) + Send + 'static,
{
    launch_blocking_with_monitor(MonitorSelection::Primary, on_ready)
}

pub fn launch_blocking_with_monitor<F>(
    monitor: MonitorSelection,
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

    let worker = std::thread::spawn(move || on_ready(initial));

    let mut app = App::with_monitor(proxy, monitor);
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
