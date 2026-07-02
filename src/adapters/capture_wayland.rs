//! XDG ScreenCast portal adapter for Wayland.
//!
//! WHY: Wayland compositors do not let regular clients read each other's frames
//! through a shared X-style root window. The portable mechanism is
//! `org.freedesktop.portal.ScreenCast`, which returns a PipeWire node id; the
//! actual frames are then pulled from PipeWire.
//!
//! This adapter:
//! 1. Negotiates a screencast session via the portal on construction
//!    (prompting the user once to pick a monitor).
//! 2. Persists the portal's `restore_token` to disk so subsequent launches
//!    don't re-prompt.
//! 3. Opens a PipeWire remote, connects a video input stream to the node id
//!    the portal returned, negotiates BGRA, and caches the latest frame in a
//!    shared buffer.
//! 4. On each `capture_primary` call, snapshots the latest cached frame and
//!    encodes it as PNG.
//!
//! CAVEATS — read these before using the adapter on a new compositor:
//!
//! - **First-launch prompt.** The portal always shows source-selection UI on
//!   first use. The `restore_token` returned suppresses subsequent prompts.
//! - **wlroots compositors.** sway / Hyprland / river support the ScreenCast
//!   portal via `xdg-desktop-portal-wlr` but the implementation has historically
//!   lagged GNOME / KDE. An alternative is the `wlr-screencopy` Wayland
//!   protocol, which gives single-frame captures with no portal handshake.
//!   We deliberately do NOT implement that here — keep it as a future option.
//! - **restore_token longevity.** The token is opaque to clients and the
//!   portal is free to invalidate it across portal upgrades; clients must be
//!   prepared to re-prompt.
//! - **Pixel format / stride.** PipeWire is free to negotiate any of the
//!   formats we offer. We prefer BGRA and convert to RGBA on capture. Strides
//!   may exceed `width * 4` (compositors may pad rows); we copy row by row.
//! - **Continuous stream vs single-shot.** The portal stream is continuous;
//!   we cache the latest frame and return it on demand. This means
//!   `capture_primary` is effectively "what is on the screen right now,
//!   modulo a few ms latency".

#![cfg(feature = "wayland")]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use image::ImageFormat;
use parking_lot::Mutex;

use crate::domain::screenshot::Screenshot;
use crate::ports::screen_capture::{CaptureError, ScreenCapture};

/// Opaque newtype for the portal's restore token. (Negative Space Programming —
/// no raw `String` in adapter signatures.)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreToken(String);

impl RestoreToken {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A raw video frame held in shared memory: a tight RGBA buffer plus its
/// pixel dimensions.
#[derive(Debug, Clone)]
struct FrameBuffer {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

/// Where on disk we persist the restore token. Lives alongside `settings.json`
/// in the same `ProjectDirs` location so the user only has one place to clear.
pub struct RestoreTokenStore {
    path: PathBuf,
}

impl RestoreTokenStore {
    pub fn at_path(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn at_project_dirs() -> Result<Self, CaptureError> {
        let dirs = directories::ProjectDirs::from("dev", "user", "kotoba")
            .ok_or(CaptureError::Backend("no config directory".into()))?;
        Ok(Self {
            path: dirs.config_dir().join("wayland-restore-token"),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Option<RestoreToken> {
        std::fs::read_to_string(&self.path)
            .ok()
            .map(|s| RestoreToken::new(s.trim().to_owned()))
    }

    pub fn save(&self, token: &RestoreToken) -> Result<(), CaptureError> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| CaptureError::Backend(format!("mkdir {}: {e}", parent.display())))?;
        }
        std::fs::write(&self.path, token.as_str())
            .map_err(|e| CaptureError::Backend(format!("write {}: {e}", self.path.display())))
    }
}

pub struct WaylandScreenCapture {
    latest: Arc<Mutex<Option<FrameBuffer>>>,
    shutdown: Option<pipewire::channel::Sender<Terminate>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Cross-thread signal asking the PipeWire mainloop to stop on Drop.
struct Terminate;

impl WaylandScreenCapture {
    /// Negotiate a screencast session through the portal and start a PipeWire
    /// stream feeding the latest frame into a shared buffer.
    ///
    /// On first use this prompts the user via the portal UI; after that the
    /// `restore_token_store` is consulted so the prompt is suppressed.
    pub async fn new(restore_token_store: RestoreTokenStore) -> Result<Self, CaptureError> {
        use ashpd::desktop::PersistMode;
        use ashpd::desktop::screencast::{
            CursorMode, Screencast, SelectSourcesOptions, SourceType,
        };

        let proxy = Screencast::new()
            .await
            .map_err(|e| CaptureError::Backend(format!("screencast proxy: {e}")))?;

        let session = proxy
            .create_session(Default::default())
            .await
            .map_err(|e| CaptureError::Backend(format!("create_session: {e}")))?;

        let existing_token = restore_token_store.load();
        let mut select_opts = SelectSourcesOptions::default()
            .set_cursor_mode(CursorMode::Hidden)
            .set_sources(SourceType::Monitor.into())
            .set_multiple(false)
            .set_persist_mode(PersistMode::ExplicitlyRevoked);
        if let Some(tok) = existing_token.as_ref() {
            select_opts = select_opts.set_restore_token(tok.as_str());
        }

        proxy
            .select_sources(&session, select_opts)
            .await
            .map_err(|e| CaptureError::Backend(format!("select_sources: {e}")))?
            .response()
            .map_err(|e| CaptureError::Backend(format!("select_sources response: {e}")))?;

        let response = proxy
            .start(&session, None, Default::default())
            .await
            .map_err(|e| classify_portal_error(&e, "start"))?
            .response()
            .map_err(|e| classify_portal_error(&e, "start response"))?;

        if let Some(token) = response.restore_token() {
            let fresh = RestoreToken::new(token);
            if existing_token.as_ref() != Some(&fresh)
                && let Err(e) = restore_token_store.save(&fresh)
            {
                tracing::warn!(
                    target: "kotoba::capture",
                    error = %e,
                    "failed to persist wayland restore token"
                );
            }
        }

        let first_stream = response
            .streams()
            .first()
            .ok_or_else(|| CaptureError::Backend("portal returned no streams".into()))?;
        let node_id = first_stream.pipe_wire_node_id();

        let fd = proxy
            .open_pipe_wire_remote(&session, Default::default())
            .await
            .map_err(|e| CaptureError::Backend(format!("open_pipe_wire_remote: {e}")))?;

        let latest: Arc<Mutex<Option<FrameBuffer>>> = Arc::new(Mutex::new(None));
        let latest_for_thread = Arc::clone(&latest);

        let (shutdown_tx, shutdown_rx) = pipewire::channel::channel::<Terminate>();

        // Run the PipeWire mainloop in a dedicated thread; it owns the proxy,
        // session, and fd so they live as long as the capture adapter.
        let thread = std::thread::Builder::new()
            .name("kotoba-pw-capture".into())
            .spawn(move || {
                let _keepalive = (proxy, session);
                if let Err(e) = pipewire_capture_loop(fd, node_id, latest_for_thread, shutdown_rx) {
                    tracing::error!(
                        target: "kotoba::capture",
                        error = %e,
                        "pipewire capture loop exited with error"
                    );
                }
            })
            .map_err(|e| CaptureError::Backend(format!("spawn pipewire thread: {e}")))?;

        tracing::info!(
            target: "kotoba::capture",
            node_id,
            "wayland screencast session started"
        );

        Ok(Self {
            latest,
            shutdown: Some(shutdown_tx),
            thread: Some(thread),
        })
    }
}

impl Drop for WaylandScreenCapture {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            // Best-effort: send a Terminate so the PipeWire mainloop quits. If
            // the channel is already torn down, the thread has likely already
            // exited.
            let _ = tx.send(Terminate);
        }
        if let Some(handle) = self.thread.take()
            && let Err(panicked) = handle.join()
        {
            tracing::warn!(
                target: "kotoba::capture",
                error = ?panicked,
                "wayland pipewire thread panicked"
            );
        }
    }
}

#[async_trait]
impl ScreenCapture for WaylandScreenCapture {
    async fn capture_primary(&self) -> Result<Screenshot, CaptureError> {
        let frame = self.latest.lock().clone().ok_or(CaptureError::Backend(
            "no pipewire frame received yet; the portal stream may not be running".into(),
        ))?;

        let image = image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba.clone())
            .ok_or_else(|| {
                CaptureError::Backend(format!(
                    "wayland frame buffer size mismatch ({}x{}, {} bytes)",
                    frame.width,
                    frame.height,
                    frame.rgba.len()
                ))
            })?;

        let mut png_bytes: Vec<u8> = Vec::new();
        let mut cursor = std::io::Cursor::new(&mut png_bytes);
        image
            .write_to(&mut cursor, ImageFormat::Png)
            .map_err(|e| CaptureError::Backend(format!("encode PNG: {e}")))?;

        Screenshot::new(png_bytes, frame.width, frame.height)
            .map_err(|e| CaptureError::Backend(format!("screenshot: {e}")))
    }
}

fn classify_portal_error(e: &ashpd::Error, ctx: &str) -> CaptureError {
    let s = e.to_string().to_ascii_lowercase();
    if s.contains("cancel") || s.contains("denied") || s.contains("permission") {
        CaptureError::PermissionDenied
    } else {
        CaptureError::Backend(format!("{ctx}: {e}"))
    }
}

/// Errors specific to driving the PipeWire mainloop on the capture thread.
#[derive(Debug, thiserror::Error)]
enum PipewireLoopError {
    #[error("pipewire main loop create: {0}")]
    MainLoop(pipewire::Error),
    #[error("pipewire context create: {0}")]
    Context(pipewire::Error),
    #[error("pipewire connect_fd: {0}")]
    Connect(pipewire::Error),
    #[error("pipewire stream create: {0}")]
    Stream(pipewire::Error),
    #[error("pipewire stream listener register: {0}")]
    Listener(pipewire::Error),
    #[error("pipewire stream connect: {0}")]
    StreamConnect(pipewire::Error),
    #[error("serialize EnumFormat POD: {0}")]
    PodSerialize(String),
    #[error("EnumFormat POD bytes did not parse as Pod")]
    PodParse,
}

/// State carried into the stream callbacks so the `process` handler knows the
/// negotiated frame dimensions / pixel layout.
struct StreamUserData {
    format: libspa::param::video::VideoInfoRaw,
    latest: Arc<Mutex<Option<FrameBuffer>>>,
}

/// Drive the PipeWire mainloop to completion: open the remote, negotiate a
/// BGRA-or-similar video format with the portal-supplied node, and write each
/// decoded frame into the shared `latest` cache. Returns when the parent
/// adapter is dropped (which sends a `Terminate` over `shutdown`).
fn pipewire_capture_loop(
    fd: std::os::fd::OwnedFd,
    node_id: u32,
    latest: Arc<Mutex<Option<FrameBuffer>>>,
    shutdown: pipewire::channel::Receiver<Terminate>,
) -> Result<(), PipewireLoopError> {
    use libspa::param::format::{MediaSubtype, MediaType};
    use libspa::param::video::VideoFormat;
    use pipewire::stream::StreamFlags;

    pipewire::init();

    let mainloop = pipewire::main_loop::MainLoopRc::new(None).map_err(PipewireLoopError::MainLoop)?;
    let context =
        pipewire::context::ContextRc::new(&mainloop, None).map_err(PipewireLoopError::Context)?;
    // SAFETY-equivalent: `connect_fd` consumes the OwnedFd we own, transferring
    // ownership into the PipeWire core. The fd was minted by the portal's
    // `OpenPipeWireRemote` call upstream and has been ours alone since; no
    // other code reads or closes it.
    let core = context
        .connect_fd(fd, None)
        .map_err(PipewireLoopError::Connect)?;

    let stream_props = pipewire::properties::properties! {
        *pipewire::keys::MEDIA_TYPE => "Video",
        *pipewire::keys::MEDIA_CATEGORY => "Capture",
        *pipewire::keys::MEDIA_ROLE => "Screen",
    };
    let stream = pipewire::stream::StreamBox::new(&core, "kotoba-screencast", stream_props)
        .map_err(PipewireLoopError::Stream)?;

    let user_data = StreamUserData {
        format: libspa::param::video::VideoInfoRaw::new(),
        latest: Arc::clone(&latest),
    };

    let _listener = stream
        .add_local_listener_with_user_data(user_data)
        .state_changed(|_stream, _data, old, new| {
            tracing::debug!(
                target: "kotoba::capture",
                old = ?old,
                new = ?new,
                "wayland stream state changed"
            );
        })
        .param_changed(|_stream, data, id, param| {
            let Some(param) = param else { return };
            if id != libspa::param::ParamType::Format.as_raw() {
                return;
            }
            let (media_type, media_subtype) = match libspa::param::format_utils::parse_format(param)
            {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!(target: "kotoba::capture", error = ?e, "failed to parse format");
                    return;
                }
            };
            if media_type != MediaType::Video || media_subtype != MediaSubtype::Raw {
                return;
            }
            if let Err(e) = data.format.parse(param) {
                tracing::warn!(target: "kotoba::capture", error = ?e, "failed to parse VideoInfoRaw");
                return;
            }
            tracing::info!(
                target: "kotoba::capture",
                format = ?data.format.format(),
                width = data.format.size().width,
                height = data.format.size().height,
                "wayland video format negotiated"
            );
        })
        .process(|stream, data| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let datas = buffer.datas_mut();
            if datas.is_empty() {
                return;
            }
            let plane = &mut datas[0];
            let chunk_offset = plane.chunk().offset() as usize;
            let chunk_size = plane.chunk().size() as usize;
            let chunk_stride = plane.chunk().stride();
            let width = data.format.size().width;
            let height = data.format.size().height;
            if width == 0 || height == 0 {
                return;
            }
            let Some(plane_bytes) = plane.data() else {
                return;
            };
            // Compositors may pad rows; respect the chunk stride and copy row
            // by row into a tight `width * 4` RGBA buffer.
            let row_bytes = (width as usize) * 4;
            let stride = if chunk_stride > 0 {
                chunk_stride as usize
            } else {
                row_bytes
            };
            let end = chunk_offset.saturating_add(chunk_size);
            if end > plane_bytes.len() {
                tracing::warn!(
                    target: "kotoba::capture",
                    offset = chunk_offset,
                    size = chunk_size,
                    buffer = plane_bytes.len(),
                    "wayland frame chunk overflows plane data"
                );
                return;
            }
            let mut rgba = Vec::with_capacity(row_bytes * height as usize);
            let raw_format = data.format.format();
            for row in 0..(height as usize) {
                let row_start = chunk_offset + row * stride;
                let row_end = row_start + row_bytes;
                if row_end > end {
                    tracing::warn!(
                        target: "kotoba::capture",
                        row,
                        row_end,
                        end,
                        "wayland frame row overflows chunk"
                    );
                    return;
                }
                let row_slice = &plane_bytes[row_start..row_end];
                match raw_format {
                    VideoFormat::RGBA | VideoFormat::RGBx => rgba.extend_from_slice(row_slice),
                    VideoFormat::BGRA | VideoFormat::BGRx => {
                        rgba.extend_from_slice(&bgra_to_rgba(row_slice));
                    }
                    other => {
                        tracing::warn!(
                            target: "kotoba::capture",
                            format = ?other,
                            "unsupported negotiated video format; dropping frame"
                        );
                        return;
                    }
                }
            }
            *data.latest.lock() = Some(FrameBuffer {
                rgba,
                width,
                height,
            });
        })
        .register()
        .map_err(PipewireLoopError::Listener)?;

    // Build the EnumFormat POD: ask for BGRA / RGBA / BGRx / RGBx at any size.
    let format_obj = libspa::pod::object!(
        libspa::utils::SpaTypes::ObjectParamFormat,
        libspa::param::ParamType::EnumFormat,
        libspa::pod::property!(
            libspa::param::format::FormatProperties::MediaType,
            Id,
            MediaType::Video
        ),
        libspa::pod::property!(
            libspa::param::format::FormatProperties::MediaSubtype,
            Id,
            MediaSubtype::Raw
        ),
        libspa::pod::property!(
            libspa::param::format::FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::BGRA,
            VideoFormat::BGRA,
            VideoFormat::RGBA,
            VideoFormat::BGRx,
            VideoFormat::RGBx,
        ),
        libspa::pod::property!(
            libspa::param::format::FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            libspa::utils::Rectangle {
                width: 1920,
                height: 1080
            },
            libspa::utils::Rectangle {
                width: 1,
                height: 1
            },
            libspa::utils::Rectangle {
                width: 8192,
                height: 8192
            }
        ),
        libspa::pod::property!(
            libspa::param::format::FormatProperties::VideoFramerate,
            Choice,
            Range,
            Fraction,
            libspa::utils::Fraction { num: 30, denom: 1 },
            libspa::utils::Fraction { num: 0, denom: 1 },
            libspa::utils::Fraction {
                num: 240,
                denom: 1
            }
        ),
    );
    let format_bytes: Vec<u8> = libspa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &libspa::pod::Value::Object(format_obj),
    )
    .map_err(|e| PipewireLoopError::PodSerialize(format!("{e:?}")))?
    .0
    .into_inner();

    let format_pod = libspa::pod::Pod::from_bytes(&format_bytes).ok_or(PipewireLoopError::PodParse)?;
    let mut params = [format_pod];

    stream
        .connect(
            libspa::utils::Direction::Input,
            Some(node_id),
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
            &mut params,
        )
        .map_err(PipewireLoopError::StreamConnect)?;

    // Wire the shutdown channel into the loop so `WaylandScreenCapture::drop`
    // can ask us to exit cleanly.
    let quit_loop = mainloop.clone();
    let _shutdown_attached = shutdown.attach(mainloop.loop_(), move |_terminate| {
        quit_loop.quit();
    });

    mainloop.run();
    Ok(())
}

/// Convert a BGRA byte buffer to RGBA in-place into a fresh allocation.
///
/// This swaps B and R for every 4-byte pixel and is the format hop we need
/// when PipeWire negotiates BGRA (which most compositors prefer) but the rest
/// of the kotoba pipeline expects RGBA.
fn bgra_to_rgba(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    for chunk in src.chunks_exact(4) {
        out.push(chunk[2]);
        out.push(chunk[1]);
        out.push(chunk[0]);
        out.push(chunk[3]);
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn restore_token_round_trips() {
        let dir = TempDir::new().unwrap();
        let store = RestoreTokenStore::at_path(dir.path().join("token"));
        let token = RestoreToken::new("portal-issued-opaque-string");
        store.save(&token).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded, token);
    }

    #[test]
    fn restore_token_load_missing_returns_none() {
        let dir = TempDir::new().unwrap();
        let store = RestoreTokenStore::at_path(dir.path().join("token"));
        assert!(store.load().is_none());
    }

    #[test]
    fn bgra_to_rgba_swaps_b_and_r_for_a_single_pixel() {
        // B=10, G=20, R=30, A=255 → R=30, G=20, B=10, A=255
        let src = [10, 20, 30, 255];
        let out = bgra_to_rgba(&src);
        assert_eq!(out, vec![30, 20, 10, 255]);
    }

    #[test]
    fn bgra_to_rgba_handles_multiple_pixels() {
        // Four pixels: (1,2,3,4) (5,6,7,8) (9,10,11,12) (13,14,15,16) in BGRA
        let src = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let out = bgra_to_rgba(&src);
        assert_eq!(
            out,
            vec![3, 2, 1, 4, 7, 6, 5, 8, 11, 10, 9, 12, 15, 14, 13, 16]
        );
    }

    #[test]
    fn bgra_to_rgba_preserves_alpha_channel() {
        let src = [0, 0, 0, 128, 255, 255, 255, 200];
        let out = bgra_to_rgba(&src);
        assert_eq!(out[3], 128);
        assert_eq!(out[7], 200);
    }

    #[test]
    fn bgra_to_rgba_empty_input_returns_empty() {
        assert!(bgra_to_rgba(&[]).is_empty());
    }

    #[test]
    fn bgra_to_rgba_ignores_trailing_partial_pixel() {
        // chunks_exact(4) drops the trailing 3 bytes — defensive: incomplete
        // pixels are nonsense for a BGRA stream and would otherwise crash.
        let src = [1, 2, 3, 4, 5, 6, 7];
        let out = bgra_to_rgba(&src);
        assert_eq!(out, vec![3, 2, 1, 4]);
    }
}
