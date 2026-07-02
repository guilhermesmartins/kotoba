use std::sync::Arc;

use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::monitor::MonitorHandle;
use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

use crate::adapters::overlay_window::command::OverlayCommand;
use crate::adapters::overlay_window::gpu::Gpu;
use crate::domain::monitor::MonitorSelection;
use crate::ports::overlay_window::OverlayError;

pub const BAND_HEIGHT_RATIO: f32 = 0.35;

#[derive(Debug)]
pub enum AppEvent {
    Command(OverlayCommand),
}

pub struct App {
    proxy: EventLoopProxy<AppEvent>,
    window: Option<Arc<Window>>,
    gpu: Option<Gpu>,
    visible: bool,
    pending_init_command: Option<OverlayCommand>,
    monitor_selection: MonitorSelection,
}

impl App {
    pub fn new(proxy: EventLoopProxy<AppEvent>) -> Self {
        Self::with_monitor(proxy, MonitorSelection::Primary)
    }

    pub fn with_monitor(
        proxy: EventLoopProxy<AppEvent>,
        monitor_selection: MonitorSelection,
    ) -> Self {
        Self {
            proxy,
            window: None,
            gpu: None,
            visible: false,
            pending_init_command: None,
            monitor_selection,
        }
    }

    fn handle_command(&mut self, command: OverlayCommand) {
        let Some(window) = self.window.as_ref().cloned() else {
            self.pending_init_command = Some(command);
            return;
        };
        let Some(gpu) = self.gpu.as_mut() else {
            self.pending_init_command = Some(command);
            return;
        };

        match command {
            OverlayCommand::Show(frame, reply) => {
                if let Err(e) = gpu.upload_frame(&frame) {
                    let _ = reply.send(Err(e));
                    return;
                }
                let _ = window.set_cursor_hittest(false);
                #[cfg(target_os = "macos")]
                crate::adapters::overlay_window::platform_macos::raise_to_front(window.as_ref());
                window.request_redraw();
                self.visible = true;
                let _ = reply.send(Ok(()));
            }
            OverlayCommand::Update(frame, reply) => {
                if let Err(e) = gpu.upload_frame(&frame) {
                    let _ = reply.send(Err(e));
                    return;
                }
                window.request_redraw();
                let _ = reply.send(Ok(()));
            }
            OverlayCommand::Hide(reply) => {
                gpu.clear_to_transparent();
                window.request_redraw();
                self.visible = false;
                let _ = reply.send(Ok(()));
            }
        }
    }

    fn pick_monitor(&self, event_loop: &ActiveEventLoop) -> Option<MonitorHandle> {
        let available: Vec<MonitorHandle> = event_loop.available_monitors().collect();
        if available.is_empty() {
            return event_loop.primary_monitor();
        }
        match &self.monitor_selection {
            MonitorSelection::Primary => event_loop
                .primary_monitor()
                .or_else(|| available.into_iter().next()),
            MonitorSelection::ByIndex(idx) => {
                let i = *idx as usize;
                available.get(i).cloned().or_else(|| {
                    tracing::warn!(
                        target: "kotoba::overlay",
                        requested = i,
                        available = available.len(),
                        "monitor index out of range; falling back to primary"
                    );
                    event_loop
                        .primary_monitor()
                        .or_else(|| available.into_iter().next())
                })
            }
            MonitorSelection::ByName(name) => available
                .iter()
                .find(|m| m.name().map(|n| n == name.as_str()).unwrap_or(false))
                .cloned()
                .or_else(|| {
                    tracing::warn!(
                        target: "kotoba::overlay",
                        requested = name.as_str(),
                        "monitor by name not found; falling back to primary"
                    );
                    event_loop
                        .primary_monitor()
                        .or_else(|| available.into_iter().next())
                }),
        }
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let monitor = self.pick_monitor(event_loop);
        let monitor_position = monitor
            .as_ref()
            .map(winit::monitor::MonitorHandle::position)
            .unwrap_or_default();
        let monitor_size = monitor
            .as_ref()
            .map(winit::monitor::MonitorHandle::size)
            .unwrap_or(PhysicalSize::new(1920, 1080));

        // The overlay is a subtitle band anchored to the bottom edge, not a
        // full-screen canvas: monitor width x 35% height. Re-rendering the
        // band every typewriter tick touches a third of the pixels a full
        // frame would.
        let band_height = ((monitor_size.height as f32) * BAND_HEIGHT_RATIO).max(1.0) as u32;
        let size = PhysicalSize::new(monitor_size.width, band_height);
        let position = PhysicalPosition::new(
            monitor_position.x,
            monitor_position.y + (monitor_size.height.saturating_sub(band_height)) as i32,
        );

        let attrs = WindowAttributes::default()
            .with_title("kotoba overlay")
            .with_transparent(true)
            .with_decorations(false)
            .with_resizable(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_position(position)
            .with_inner_size(size)
            .with_visible(true);

        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                tracing::error!("create_window failed: {e}");
                return;
            }
        };

        let _ = window.set_cursor_hittest(false);

        #[cfg(target_os = "macos")]
        {
            crate::adapters::overlay_window::platform_macos::configure_for_overlay(window.as_ref());
            crate::adapters::overlay_window::platform_macos::raise_to_front(window.as_ref());
        }

        match Gpu::new(Arc::clone(&window)) {
            Ok(mut gpu) => {
                gpu.clear_to_transparent();
                window.request_redraw();
                self.window = Some(window);
                self.gpu = Some(gpu);
                if let Some(cmd) = self.pending_init_command.take() {
                    self.handle_command(cmd);
                }
            }
            Err(e) => {
                tracing::error!("gpu init failed: {e}");
            }
        }
    }

    #[allow(clippy::wildcard_enum_match_arm)]
    fn window_event(&mut self, _event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let WindowEvent::RedrawRequested = event
            && let Some(gpu) = &self.gpu
            && let Err(e) = gpu.render()
        {
            let msg = format!("{e}");
            if msg.contains("Occluded") || msg.contains("Lost") || msg.contains("Outdated") {
                tracing::debug!("render skipped: {e}");
            } else {
                tracing::warn!("render failed: {e}");
            }
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::Command(cmd) => self.handle_command(cmd),
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = &self.proxy;
        let _: Result<(), OverlayError> = Ok(());
    }
}
