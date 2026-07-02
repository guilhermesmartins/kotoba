#![cfg(target_os = "windows")]

use std::sync::Arc;

use async_trait::async_trait;
use parking_lot::Mutex;
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_FLAG, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_MORE_DATA, DXGI_ERROR_WAIT_TIMEOUT,
    DXGI_OUTDUPL_FRAME_INFO, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput, IDXGIOutput1,
    IDXGIOutputDuplication, IDXGIResource,
};
use windows::core::Interface;

use crate::ports::change_detector::{ChangeDetector, ChangeError, ChangeOutcome};

const ACQUIRE_TIMEOUT_MS: u32 = 16;

pub struct DxgiChangeDetector {
    inner: Arc<Mutex<Inner>>,
}

struct Inner {
    duplication: IDXGIOutputDuplication,
    _device: ID3D11Device,
}

impl DxgiChangeDetector {
    /// Construct a duplication for the IDXGIOutput at the given index on
    /// adapter 0. `monitor_index` matches the order returned by
    /// `IDXGIAdapter1::EnumOutputs`, which should match the order
    /// `xcap::Monitor::all()` exposes on the same machine.
    ///
    /// Multi-adapter setups (separate GPUs) are not currently supported here —
    /// the change detector always walks adapter 0. A monitor wired to adapter 1
    /// will fail with `Backend("EnumOutputs(N)")` and the worker falls back to
    /// the hash-based detector.
    pub fn new(monitor_index: u32) -> Result<Self, ChangeError> {
        let inner = Self::initialize(monitor_index)?;
        Ok(Self {
            inner: Arc::new(Mutex::new(inner)),
        })
    }

    fn initialize(monitor_index: u32) -> Result<Inner, ChangeError> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()
                .map_err(|e| ChangeError::Backend(format!("CreateDXGIFactory1: {e}")))?;

            let adapter: IDXGIAdapter1 = factory
                .EnumAdapters1(0)
                .map_err(|e| ChangeError::Backend(format!("EnumAdapters1(0): {e}")))?;

            let output: IDXGIOutput = adapter
                .EnumOutputs(monitor_index)
                .map_err(|e| ChangeError::Backend(format!("EnumOutputs({monitor_index}): {e}")))?;

            let output1: IDXGIOutput1 = output
                .cast()
                .map_err(|e| ChangeError::Backend(format!("IDXGIOutput1 cast: {e}")))?;

            let mut device: Option<ID3D11Device> = None;
            let mut feature_level: D3D_FEATURE_LEVEL = D3D_FEATURE_LEVEL::default();
            let feature_levels = [D3D_FEATURE_LEVEL_11_0];
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                Some(&mut feature_level),
                None,
            )
            .map_err(|e| ChangeError::Backend(format!("D3D11CreateDevice: {e}")))?;

            let device = device
                .ok_or_else(|| ChangeError::Backend("D3D11CreateDevice returned null".into()))?;

            let duplication: IDXGIOutputDuplication = output1
                .DuplicateOutput(&device)
                .map_err(|e| ChangeError::Backend(format!("DuplicateOutput: {e}")))?;

            Ok(Inner {
                duplication,
                _device: device,
            })
        }
    }
}

#[async_trait]
impl ChangeDetector for DxgiChangeDetector {
    async fn poll(&self) -> Result<ChangeOutcome, ChangeError> {
        let inner = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || poll_blocking(&inner))
            .await
            .map_err(|e| ChangeError::Backend(format!("spawn_blocking join: {e}")))?
    }
}

fn poll_blocking(inner: &Mutex<Inner>) -> Result<ChangeOutcome, ChangeError> {
    let inner = inner.lock();
    unsafe {
        let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        match inner
            .duplication
            .AcquireNextFrame(ACQUIRE_TIMEOUT_MS, &mut frame_info, &mut resource)
        {
            Ok(()) => {}
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                return Ok(ChangeOutcome::NoChange);
            }
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => {
                return Err(ChangeError::Backend(
                    "desktop duplication access lost".into(),
                ));
            }
            Err(e) => {
                return Err(ChangeError::Backend(format!("AcquireNextFrame: {e}")));
            }
        }

        let result = collect_dirty_rects(&inner.duplication, &frame_info);

        if let Err(e) = inner.duplication.ReleaseFrame() {
            return Err(ChangeError::Backend(format!("ReleaseFrame: {e}")));
        }

        result
    }
}

unsafe fn collect_dirty_rects(
    duplication: &IDXGIOutputDuplication,
    frame_info: &DXGI_OUTDUPL_FRAME_INFO,
) -> Result<ChangeOutcome, ChangeError> {
    if frame_info.TotalMetadataBufferSize == 0 {
        return Ok(ChangeOutcome::NoChange);
    }

    let mut required: u32 = 0;
    let probe = unsafe { duplication.GetFrameDirtyRects(0, std::ptr::null_mut(), &mut required) };
    if let Err(e) = probe
        && e.code() != DXGI_ERROR_MORE_DATA
    {
        return Err(ChangeError::Backend(format!(
            "GetFrameDirtyRects probe: {e}"
        )));
    }

    if required == 0 {
        return Ok(ChangeOutcome::NoChange);
    }

    let rect_size = std::mem::size_of::<RECT>() as u32;
    let count = (required / rect_size) as usize;
    let mut buf: Vec<RECT> = vec![RECT::default(); count];
    let mut filled: u32 = 0;
    unsafe {
        duplication
            .GetFrameDirtyRects(required, buf.as_mut_ptr(), &mut filled)
            .map_err(|e| ChangeError::Backend(format!("GetFrameDirtyRects fill: {e}")))?;
    }

    let actual_count = (filled / rect_size) as usize;
    let any_real_rect = buf
        .iter()
        .take(actual_count)
        .any(|rect| rect.right > rect.left && rect.bottom > rect.top);

    if any_real_rect {
        Ok(ChangeOutcome::Changed)
    } else {
        Ok(ChangeOutcome::NoChange)
    }
}
