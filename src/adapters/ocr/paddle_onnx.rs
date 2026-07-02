use std::path::PathBuf;

use async_trait::async_trait;

use crate::domain::language::LanguageCode;
use crate::ports::on_device_ocr::{OnDeviceOcr, OnDeviceOcrError};

/// PaddleOCR PP-OCRv5 mobile ONNX adapter — universal cross-platform fallback.
///
/// Gated behind the `paddle-fallback` Cargo feature so platform-native builds
/// (Apple Vision on macOS, WinRT OCR on Windows) don't ship ONNX Runtime by
/// default. On the feature build, this is the Linux on-device adapter and the
/// fallback when a system OCR doesn't cover the user's target language.
pub struct PaddleOnnxOcr {
    #[cfg_attr(not(feature = "paddle-fallback"), allow(dead_code))]
    model_dir: Option<PathBuf>,
    #[allow(dead_code)]
    languages: Vec<String>,
    #[cfg(feature = "paddle-fallback")]
    inner: std::sync::Arc<tokio::sync::OnceCell<Result<imp::Engine, OnDeviceOcrError>>>,
}

/// Detection postprocess output for the `paddle_detect_demo` example.
///
/// Public only when the `paddle-fallback` feature is enabled. Returned tuples
/// are `(x, y, width, height)` of the axis-aligned bbox derived from the
/// detected rotated quad. For richer access including quad corners, see
/// [`demo_detect_quads`].
#[cfg(feature = "paddle-fallback")]
pub fn demo_detect_boxes(
    probmap: &[f32],
    h: usize,
    w: usize,
    orig_w: u32,
    orig_h: u32,
) -> Result<Vec<(u32, u32, u32, u32)>, &'static str> {
    let quads = demo_detect_quads(probmap, h, w, orig_w, orig_h)?;
    Ok(quads
        .into_iter()
        .map(|q| {
            let bbox = q.bbox;
            (bbox.0, bbox.1, bbox.2, bbox.3)
        })
        .collect())
}

/// Richer detection postprocess output exposing the rotated quad corners and
/// rotation angle alongside the axis-aligned bbox. Used by the
/// `paddle_detect_demo` example to surface rotation information for debugging.
#[cfg(feature = "paddle-fallback")]
pub struct DemoDetectedQuad {
    /// Four corners in source-image coordinates, ordered TL → TR → BR → BL.
    pub corners: [(f32, f32); 4],
    /// `(x, y, w, h)` axis-aligned bbox of the quad in source-image coords.
    pub bbox: (u32, u32, u32, u32),
    /// Rotation angle in degrees, measured from the TL→TR edge against the
    /// horizontal axis. Range `[-90.0, 90.0]`.
    pub angle_deg: f32,
}

/// Detection postprocess returning rotated quads. Same input contract as
/// [`demo_detect_boxes`].
#[cfg(feature = "paddle-fallback")]
pub fn demo_detect_quads(
    probmap: &[f32],
    h: usize,
    w: usize,
    orig_w: u32,
    orig_h: u32,
) -> Result<Vec<DemoDetectedQuad>, &'static str> {
    if probmap.len() != h * w {
        return Err("probmap len != h * w");
    }
    if w == 0 || h == 0 {
        return Ok(Vec::new());
    }
    let arr =
        ndarray::ArrayView2::from_shape((h, w), probmap).map_err(|_| "probmap shape mismatch")?;
    let sx = orig_w as f32 / w as f32;
    let sy = orig_h as f32 / h as f32;
    let quads = imp::extract_boxes(arr, imp::PaddleDetConfig::default(), sx, sy, orig_w, orig_h);
    Ok(quads
        .into_iter()
        .filter_map(|q| {
            let bbox = q.axis_aligned_bbox()?;
            Some(DemoDetectedQuad {
                corners: q.corners(),
                bbox: (bbox.x, bbox.y, bbox.w, bbox.h),
                angle_deg: q.angle_deg(),
            })
        })
        .collect())
}

impl PaddleOnnxOcr {
    /// Construct a new adapter biased toward `primary`.
    ///
    /// `primary`: the user's target language. PP-OCRv5 mobile is multilingual
    /// by default so the recognition path doesn't take a hint, but the tag is
    /// stored on the struct for observability and to keep the constructor
    /// signature symmetrical with `AppleVisionOcr`/`WinRtOcr`.
    ///
    /// `model_dir`: optional override for where ONNX model files live. When
    /// `None`, defaults to `directories::ProjectDirs::from("dev", "user", "kotoba")
    /// .cache_dir()/models/paddle`. The environment variable `HARO_PADDLE_MODEL_DIR`
    /// takes precedence over both.
    pub fn new(
        primary: &LanguageCode,
        model_dir: Option<PathBuf>,
    ) -> Result<Self, OnDeviceOcrError> {
        let resolved = std::env::var_os("HARO_PADDLE_MODEL_DIR")
            .map(PathBuf::from)
            .or(model_dir);
        Ok(Self {
            model_dir: resolved,
            languages: vec![primary.as_str().to_owned()],
            #[cfg(feature = "paddle-fallback")]
            inner: std::sync::Arc::new(tokio::sync::OnceCell::new()),
        })
    }

    #[cfg(test)]
    pub(crate) fn languages(&self) -> &[String] {
        &self.languages
    }
}

#[async_trait]
impl OnDeviceOcr for PaddleOnnxOcr {
    async fn recognize(&self, png_bytes: &[u8]) -> Result<String, OnDeviceOcrError> {
        #[cfg(feature = "paddle-fallback")]
        {
            let model_dir = self.model_dir.clone();
            let inner = std::sync::Arc::clone(&self.inner);

            let engine = inner
                .get_or_init(|| async { imp::Engine::initialize(model_dir).await })
                .await
                .as_ref()
                .map_err(Clone::clone)?;

            let png = png_bytes.to_vec();
            let engine = engine.clone();
            tokio::task::spawn_blocking(move || engine.recognize_blocking(&png))
                .await
                .map_err(|e| OnDeviceOcrError::Backend(format!("join: {e}")))?
        }
        #[cfg(not(feature = "paddle-fallback"))]
        {
            let _ = png_bytes;
            let _ = (&self.model_dir, &self.languages);
            Err(OnDeviceOcrError::NotSupported)
        }
    }
}

#[cfg(feature = "paddle-fallback")]
mod imp {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use image::{GenericImageView, GrayImage, ImageReader, Luma};
    use imageproc::contours::find_contours;
    use imageproc::geometry::{convex_hull, min_area_rect};
    use imageproc::point::Point;
    use ndarray::{Array, Array4, ArrayView2, Axis};
    use ort::execution_providers::ExecutionProviderDispatch;
    use ort::session::Session;
    use ort::session::builder::GraphOptimizationLevel;
    use ort::value::TensorRef;
    use parking_lot::Mutex;
    use tokio::io::AsyncWriteExt;

    use crate::ports::on_device_ocr::OnDeviceOcrError;

    /// Default canonical sources for PP-OCRv5 mobile ONNX artifacts.
    ///
    /// These URLs are overridable via the environment variables
    /// `HARO_PADDLE_DET_URL`, `HARO_PADDLE_REC_URL`, and `HARO_PADDLE_DICT_URL`.
    const DEFAULT_DET_URL: &str =
        "https://huggingface.co/ilaylow/PP_OCRv5_mobile_onnx/resolve/main/ppocrv5_det.onnx";
    const DEFAULT_REC_URL: &str =
        "https://huggingface.co/ilaylow/PP_OCRv5_mobile_onnx/resolve/main/ppocrv5_rec.onnx";
    const DEFAULT_DICT_URL: &str = "https://raw.githubusercontent.com/PaddlePaddle/PaddleOCR/main/ppocr/utils/dict/ppocrv5_dict.txt";

    const DET_FILE: &str = "ppocrv5_det.onnx";
    const REC_FILE: &str = "ppocrv5_rec.onnx";
    const DICT_FILE: &str = "ppocrv5_dict.txt";

    /// Detector input geometry. PP-OCRv5 mobile det is trained for shorter
    /// edge 736 / longer edge 960; we use the canonical 960x960 square to keep
    /// preprocessing simple at the cost of a little throughput.
    const DET_INPUT_SIZE: u32 = 960;

    /// Recognizer input height. Width is variable but must be a multiple of 8.
    const REC_INPUT_HEIGHT: u32 = 48;
    const REC_INPUT_MAX_WIDTH: u32 = 320;

    /// Detector postprocess thresholds. Opaque value object — fields are
    /// private; construction goes through [`PaddleDetConfig::new`] which
    /// validates each parameter is within the band PaddleOCR's DB head was
    /// trained against. Defaults match the reference Python implementation
    /// (`ppocr/postprocess/db_postprocess.py`).
    ///
    /// `use_perspective_warp` switches the crop strategy: `true` (default) is
    /// "Option B" — the recognition stage perspective-warps each rotated quad
    /// into a horizontal 48-tall strip before recognition, matching the
    /// canonical PaddleOCR Python pipeline. `false` is "Option A" — the
    /// recognition stage crops the axis-aligned bbox of the dilated quad,
    /// which is faster but loses accuracy on skewed text. The flag exists as
    /// a backward-compat safety valve; CLI/Settings exposure is intentionally
    /// deferred.
    #[derive(Debug, Clone, Copy)]
    pub(super) struct PaddleDetConfig {
        bin_threshold: f32,
        box_threshold: f32,
        unclip_ratio: f32,
        min_area: f32,
        use_perspective_warp: bool,
    }

    /// Failure modes for [`PaddleDetConfig::new`]. Each variant pins down a
    /// specific illegal-state shape so the call site cannot conflate them.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum PaddleDetConfigError {
        BinThresholdOutOfRange,
        BoxThresholdOutOfRange,
        UnclipRatioOutOfRange,
        MinAreaNegative,
    }

    impl PaddleDetConfig {
        pub(super) fn new(
            bin_threshold: f32,
            box_threshold: f32,
            unclip_ratio: f32,
            min_area: f32,
            use_perspective_warp: bool,
        ) -> Result<Self, PaddleDetConfigError> {
            if !(0.0..=1.0).contains(&bin_threshold) {
                return Err(PaddleDetConfigError::BinThresholdOutOfRange);
            }
            if !(0.0..=1.0).contains(&box_threshold) {
                return Err(PaddleDetConfigError::BoxThresholdOutOfRange);
            }
            if !(1.0..=3.0).contains(&unclip_ratio) {
                return Err(PaddleDetConfigError::UnclipRatioOutOfRange);
            }
            if !min_area.is_finite() || min_area < 0.0 {
                return Err(PaddleDetConfigError::MinAreaNegative);
            }
            Ok(Self {
                bin_threshold,
                box_threshold,
                unclip_ratio,
                min_area,
                use_perspective_warp,
            })
        }

        pub(super) fn bin_threshold(&self) -> f32 {
            self.bin_threshold
        }
        pub(super) fn box_threshold(&self) -> f32 {
            self.box_threshold
        }
        pub(super) fn unclip_ratio(&self) -> f32 {
            self.unclip_ratio
        }
        pub(super) fn min_area(&self) -> f32 {
            self.min_area
        }
        pub(super) fn use_perspective_warp(&self) -> bool {
            self.use_perspective_warp
        }
    }

    impl Default for PaddleDetConfig {
        fn default() -> Self {
            // `new` cannot fail on these literal defaults — they live inside
            // every validated band. `unwrap_or_else` with a no-panic fallback
            // satisfies the `unwrap_used`/`expect_used` clippy lints.
            Self::new(0.3, 0.6, 1.5, 10.0, true).unwrap_or(Self {
                bin_threshold: 0.3,
                box_threshold: 0.6,
                unclip_ratio: 1.5,
                min_area: 10.0,
                use_perspective_warp: true,
            })
        }
    }

    #[derive(Clone)]
    pub(super) struct Engine {
        inner: Arc<EngineInner>,
    }

    struct EngineInner {
        det_session: Mutex<Session>,
        rec_session: Mutex<Session>,
        rec_vocab: Vec<String>,
        det_config: PaddleDetConfig,
    }

    impl Engine {
        pub(super) async fn initialize(
            override_dir: Option<PathBuf>,
        ) -> Result<Self, OnDeviceOcrError> {
            let cache_dir = resolve_cache_dir(override_dir)?;
            tokio::fs::create_dir_all(&cache_dir).await.map_err(|e| {
                OnDeviceOcrError::Backend(format!("mkdir {}: {e}", cache_dir.display()))
            })?;

            let det_url = env_or_default("HARO_PADDLE_DET_URL", DEFAULT_DET_URL);
            let rec_url = env_or_default("HARO_PADDLE_REC_URL", DEFAULT_REC_URL);
            let dict_url = env_or_default("HARO_PADDLE_DICT_URL", DEFAULT_DICT_URL);

            let det_path = cache_dir.join(DET_FILE);
            let rec_path = cache_dir.join(REC_FILE);
            let dict_path = cache_dir.join(DICT_FILE);

            ensure_downloaded(&det_url, &det_path).await?;
            ensure_downloaded(&rec_url, &rec_path).await?;
            ensure_downloaded(&dict_url, &dict_path).await?;

            let dict_bytes = tokio::fs::read(&dict_path).await.map_err(|e| {
                OnDeviceOcrError::Backend(format!("read dict {}: {e}", dict_path.display()))
            })?;
            let rec_vocab = parse_dict(&dict_bytes);

            let det_session = tokio::task::spawn_blocking({
                let path = det_path.clone();
                move || build_session(&path)
            })
            .await
            .map_err(|e| OnDeviceOcrError::Backend(format!("det join: {e}")))??;

            let rec_session = tokio::task::spawn_blocking({
                let path = rec_path.clone();
                move || build_session(&path)
            })
            .await
            .map_err(|e| OnDeviceOcrError::Backend(format!("rec join: {e}")))??;

            tracing::info!(
                target: "kotoba::paddle",
                det = %det_path.display(),
                rec = %rec_path.display(),
                vocab = rec_vocab.len(),
                "paddle ONNX engine ready"
            );

            Ok(Self {
                inner: Arc::new(EngineInner {
                    det_session: Mutex::new(det_session),
                    rec_session: Mutex::new(rec_session),
                    rec_vocab,
                    det_config: PaddleDetConfig::default(),
                }),
            })
        }

        pub(super) fn recognize_blocking(
            &self,
            png_bytes: &[u8],
        ) -> Result<String, OnDeviceOcrError> {
            let image = decode_png(png_bytes)?;
            let quads = detect_text_boxes(&self.inner.det_session, &image, self.inner.det_config)?;
            if quads.is_empty() {
                return Ok(String::new());
            }
            let mut lines: Vec<String> = Vec::with_capacity(quads.len());
            for quad in quads {
                let crop = match self.inner.det_config.use_perspective_warp() {
                    true => warp_quad_to_rec_strip(&image, &quad),
                    false => crop_aabb_for_rec(&image, &quad),
                };
                let Some(crop) = crop else { continue };
                if crop.width() == 0 || crop.height() == 0 {
                    continue;
                }
                let text = recognize_crop(&self.inner.rec_session, &self.inner.rec_vocab, &crop)?;
                if !text.trim().is_empty() {
                    lines.push(text);
                }
            }
            Ok(lines.join("\n"))
        }
    }

    fn resolve_cache_dir(override_dir: Option<PathBuf>) -> Result<PathBuf, OnDeviceOcrError> {
        if let Some(p) = override_dir {
            return Ok(p);
        }
        let dirs = directories::ProjectDirs::from("dev", "user", "kotoba").ok_or_else(|| {
            OnDeviceOcrError::Backend(
                "ProjectDirs unavailable: cannot resolve paddle cache dir".into(),
            )
        })?;
        Ok(dirs.cache_dir().join("models").join("paddle"))
    }

    fn env_or_default(key: &str, default: &str) -> String {
        std::env::var(key).unwrap_or_else(|_| default.to_owned())
    }

    async fn ensure_downloaded(url: &str, dest: &Path) -> Result<(), OnDeviceOcrError> {
        if tokio::fs::metadata(dest).await.is_ok() {
            return Ok(());
        }
        tracing::info!(
            target: "kotoba::paddle",
            url = %url,
            dest = %dest.display(),
            "downloading paddle artifact"
        );
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(300))
            .build()
            .map_err(|e| OnDeviceOcrError::Backend(format!("model download client: {e}")))?;
        let resp =
            client.get(url).send().await.map_err(|e| {
                OnDeviceOcrError::Backend(format!("model download: GET {url}: {e}"))
            })?;
        let resp = resp
            .error_for_status()
            .map_err(|e| OnDeviceOcrError::Backend(format!("model download: {url}: {e}")))?;
        let bytes = resp.bytes().await.map_err(|e| {
            OnDeviceOcrError::Backend(format!("model download: read body {url}: {e}"))
        })?;

        let tmp = dest.with_extension("partial");
        let mut file = tokio::fs::File::create(&tmp).await.map_err(|e| {
            OnDeviceOcrError::Backend(format!("model download: create {}: {e}", tmp.display()))
        })?;
        file.write_all(&bytes).await.map_err(|e| {
            OnDeviceOcrError::Backend(format!("model download: write {}: {e}", tmp.display()))
        })?;
        file.flush().await.map_err(|e| {
            OnDeviceOcrError::Backend(format!("model download: flush {}: {e}", tmp.display()))
        })?;
        drop(file);
        tokio::fs::rename(&tmp, dest).await.map_err(|e| {
            OnDeviceOcrError::Backend(format!(
                "model download: rename {} -> {}: {e}",
                tmp.display(),
                dest.display()
            ))
        })?;
        tracing::info!(
            target: "kotoba::paddle",
            dest = %dest.display(),
            bytes = bytes.len(),
            "download complete"
        );
        Ok(())
    }

    fn parse_dict(bytes: &[u8]) -> Vec<String> {
        let text = String::from_utf8_lossy(bytes);
        let mut vocab: Vec<String> = vec!["<blank>".to_owned()];
        for raw_line in text.lines() {
            let trimmed = raw_line.trim_end_matches(['\r', '\n']);
            vocab.push(trimmed.to_owned());
        }
        vocab.push(" ".to_owned());
        vocab
    }

    fn build_session(path: &Path) -> Result<Session, OnDeviceOcrError> {
        let mut builder = Session::builder()
            .map_err(|e| OnDeviceOcrError::Backend(format!("session builder: {e}")))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| OnDeviceOcrError::Backend(format!("opt level: {e}")))?
            .with_intra_threads(num_cpus_safe())
            .map_err(|e| OnDeviceOcrError::Backend(format!("intra threads: {e}")))?;

        let providers: Vec<ExecutionProviderDispatch> = preferred_providers();
        if !providers.is_empty() {
            builder = builder
                .with_execution_providers(providers)
                .map_err(|e| OnDeviceOcrError::Backend(format!("EP: {e}")))?;
        }

        builder
            .commit_from_file(path)
            .map_err(|e| OnDeviceOcrError::Backend(format!("load {}: {e}", path.display())))
    }

    fn preferred_providers() -> Vec<ExecutionProviderDispatch> {
        #[cfg(all(target_os = "macos", feature = "paddle-fallback"))]
        {
            use ort::execution_providers::CoreMLExecutionProvider;
            vec![CoreMLExecutionProvider::default().build()]
        }
        #[cfg(not(all(target_os = "macos", feature = "paddle-fallback")))]
        {
            Vec::new()
        }
    }

    fn num_cpus_safe() -> usize {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
    }

    fn decode_png(png_bytes: &[u8]) -> Result<image::RgbImage, OnDeviceOcrError> {
        let cursor = std::io::Cursor::new(png_bytes);
        let reader = ImageReader::new(cursor)
            .with_guessed_format()
            .map_err(|e| OnDeviceOcrError::Decode(format!("sniff: {e}")))?;
        let img = reader
            .decode()
            .map_err(|e| OnDeviceOcrError::Decode(format!("decode: {e}")))?;
        Ok(img.to_rgb8())
    }

    #[derive(Debug, Clone, Copy)]
    pub(super) struct Bbox {
        pub(super) x: u32,
        pub(super) y: u32,
        pub(super) w: u32,
        pub(super) h: u32,
    }

    /// Rotated text quad in source-image coordinates with corners ordered
    /// top-left, top-right, bottom-right, bottom-left (clockwise from TL after
    /// the rotation-aware reorder; see [`order_corners_clockwise`]).
    ///
    /// Adapter-internal type; not part of the OCR port contract. Carried from
    /// detection postprocess into the recognition stage so the perspective
    /// warp can rectify skewed text instead of cropping the (sqrt(2)x larger)
    /// axis-aligned bbox.
    #[derive(Debug, Clone, Copy)]
    pub(super) struct Quad {
        corners: [(f32, f32); 4],
    }

    impl Quad {
        pub(super) fn new(corners: [(f32, f32); 4]) -> Self {
            Self {
                corners: order_corners_clockwise(corners),
            }
        }

        /// Construct without re-ordering. Caller asserts the corners are
        /// already in TL→TR→BR→BL order.
        #[cfg(test)]
        pub(super) fn from_ordered(corners: [(f32, f32); 4]) -> Self {
            Self { corners }
        }

        pub(super) fn corners(&self) -> [(f32, f32); 4] {
            self.corners
        }

        /// Mean of the TL→TR and BL→BR edge lengths. This is the "width" the
        /// perspective warp targets — preserving the text-line direction.
        pub(super) fn width(&self) -> f32 {
            let top = point_distance(self.corners[0], self.corners[1]);
            let bot = point_distance(self.corners[3], self.corners[2]);
            0.5 * (top + bot)
        }

        /// Mean of the TL→BL and TR→BR edge lengths. Equals text strip height
        /// (= the dimension recognition will compress to its fixed 48px).
        pub(super) fn height(&self) -> f32 {
            let left = point_distance(self.corners[0], self.corners[3]);
            let right = point_distance(self.corners[1], self.corners[2]);
            0.5 * (left + right)
        }

        /// Rotation angle (degrees) of the TL→TR edge against +x, range
        /// `[-90, 90]`. Used only for diagnostics; the perspective warp is
        /// angle-agnostic.
        pub(super) fn angle_deg(&self) -> f32 {
            let (x0, y0) = self.corners[0];
            let (x1, y1) = self.corners[1];
            (y1 - y0).atan2(x1 - x0).to_degrees()
        }

        /// Axis-aligned bbox clamped to `[0, image_w] x [0, image_h]`. Returns
        /// `None` if the resulting rect is empty (entirely off-image). Used by
        /// the Option-A fallback path and by the demo formatter.
        pub(super) fn axis_aligned_bbox(&self) -> Option<Bbox> {
            let xs = [
                self.corners[0].0,
                self.corners[1].0,
                self.corners[2].0,
                self.corners[3].0,
            ];
            let ys = [
                self.corners[0].1,
                self.corners[1].1,
                self.corners[2].1,
                self.corners[3].1,
            ];
            let min_x = xs.iter().copied().fold(f32::INFINITY, f32::min).max(0.0);
            let max_x = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let min_y = ys.iter().copied().fold(f32::INFINITY, f32::min).max(0.0);
            let max_y = ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            if max_x <= min_x || max_y <= min_y {
                return None;
            }
            Some(Bbox {
                x: min_x.floor() as u32,
                y: min_y.floor() as u32,
                w: (max_x.ceil() - min_x.floor()) as u32,
                h: (max_y.ceil() - min_y.floor()) as u32,
            })
        }
    }

    fn point_distance(a: (f32, f32), b: (f32, f32)) -> f32 {
        let dx = a.0 - b.0;
        let dy = a.1 - b.1;
        (dx * dx + dy * dy).sqrt()
    }

    /// Reorder 4 corners into TL → TR → BR → BL (clockwise from top-left in
    /// screen coords, +y down).
    ///
    /// Standard PaddleOCR trick (same as the reference Python in
    /// `ppocr/postprocess/db_postprocess.py::DBPostProcess.get_mini_boxes`):
    ///
    /// 1. Sort by y, then x. The two smallest-y points are "top"; the two
    ///    largest-y are "bottom".
    /// 2. Within "top", smaller x is TL, larger x is TR.
    /// 3. Within "bottom", smaller x is BL, larger x is BR.
    ///
    /// For boxes rotated > 45° the visual semantics of TL/TR/etc. flip — but
    /// the perspective warp downstream is mathematically correct regardless;
    /// the recognizer sees the text in whatever orientation the corner order
    /// implies. PaddleOCR makes no rotation-correction at this stage either.
    fn order_corners_clockwise(corners: [(f32, f32); 4]) -> [(f32, f32); 4] {
        let mut sorted = corners;
        sorted.sort_by(|a, b| match a.1.partial_cmp(&b.1) {
            Some(std::cmp::Ordering::Equal) | None => a
                .0
                .partial_cmp(&b.0)
                .unwrap_or(std::cmp::Ordering::Equal),
            Some(order) => order,
        });
        let (top_a, top_b) = (sorted[0], sorted[1]);
        let (bot_a, bot_b) = (sorted[2], sorted[3]);
        let (tl, tr) = if top_a.0 <= top_b.0 {
            (top_a, top_b)
        } else {
            (top_b, top_a)
        };
        let (bl, br) = if bot_a.0 <= bot_b.0 {
            (bot_a, bot_b)
        } else {
            (bot_b, bot_a)
        };
        [tl, tr, br, bl]
    }

    fn detect_text_boxes(
        session: &Mutex<Session>,
        image: &image::RgbImage,
        config: PaddleDetConfig,
    ) -> Result<Vec<Quad>, OnDeviceOcrError> {
        let (orig_w, orig_h) = (image.width(), image.height());
        if orig_w == 0 || orig_h == 0 {
            return Ok(Vec::new());
        }

        let scale =
            (DET_INPUT_SIZE as f32 / orig_w as f32).min(DET_INPUT_SIZE as f32 / orig_h as f32);
        let new_w = ((orig_w as f32 * scale).round() as u32).max(1);
        let new_h = ((orig_h as f32 * scale).round() as u32).max(1);

        let resized =
            image::imageops::resize(image, new_w, new_h, image::imageops::FilterType::Triangle);

        let mut padded = image::RgbImage::new(DET_INPUT_SIZE, DET_INPUT_SIZE);
        image::imageops::overlay(&mut padded, &resized, 0, 0);

        // CHW normalized [0,1], standard ImageNet mean/std for PaddleOCR det.
        const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
        const STD: [f32; 3] = [0.229, 0.224, 0.225];

        let mut tensor: Array4<f32> =
            Array::zeros((1, 3, DET_INPUT_SIZE as usize, DET_INPUT_SIZE as usize));
        for (x, y, pixel) in padded.enumerate_pixels() {
            let [r, g, b] = pixel.0;
            tensor[[0, 0, y as usize, x as usize]] = (r as f32 / 255.0 - MEAN[0]) / STD[0];
            tensor[[0, 1, y as usize, x as usize]] = (g as f32 / 255.0 - MEAN[1]) / STD[1];
            tensor[[0, 2, y as usize, x as usize]] = (b as f32 / 255.0 - MEAN[2]) / STD[2];
        }

        let mut session = session.lock();
        let input_name = session
            .inputs()
            .first()
            .map(|i| i.name().to_owned())
            .ok_or_else(|| OnDeviceOcrError::Backend("det: model has no inputs".into()))?;
        let output_name = session
            .outputs()
            .first()
            .map(|o| o.name().to_owned())
            .ok_or_else(|| OnDeviceOcrError::Backend("det: model has no outputs".into()))?;
        let tensor_ref = TensorRef::from_array_view(tensor.view())
            .map_err(|e| OnDeviceOcrError::Backend(format!("det input: {e}")))?;

        let outputs = session
            .run(ort::inputs![input_name => tensor_ref])
            .map_err(|e| OnDeviceOcrError::Backend(format!("det run: {e}")))?;

        let value = outputs.get(&output_name).ok_or_else(|| {
            OnDeviceOcrError::Backend(format!("det: missing output {output_name}"))
        })?;
        let prob = value
            .try_extract_array::<f32>()
            .map_err(|e| OnDeviceOcrError::Backend(format!("det extract: {e}")))?;
        let probmap = prob.into_owned();
        drop(outputs);
        drop(session);
        let probmap_view = probmap_to_2d(&probmap)?;
        // The detector resized + letterbox-pads the input by a uniform `scale`,
        // so probmap pixels map back to the source via dividing by that same
        // factor on both axes.
        let boxes = extract_boxes(probmap_view, config, 1.0 / scale, 1.0 / scale, orig_w, orig_h);
        Ok(boxes)
    }

    /// Collapse the detector probability tensor (`[1,1,H,W]` or `[1,H,W]`) into
    /// the 2D view that downstream postprocess expects.
    fn probmap_to_2d(
        probmap: &ndarray::ArrayD<f32>,
    ) -> Result<ArrayView2<'_, f32>, OnDeviceOcrError> {
        let view = probmap.view();
        match view.shape() {
            [1, 1, _h, _w] => view
                .index_axis_move(Axis(0), 0)
                .index_axis_move(Axis(0), 0)
                .into_dimensionality::<ndarray::Ix2>()
                .map_err(|e| OnDeviceOcrError::Backend(format!("det probmap shape: {e}"))),
            [1, _h, _w] => view
                .index_axis_move(Axis(0), 0)
                .into_dimensionality::<ndarray::Ix2>()
                .map_err(|e| OnDeviceOcrError::Backend(format!("det probmap shape: {e}"))),
            other => Err(OnDeviceOcrError::Backend(format!(
                "unexpected det output shape {other:?}"
            ))),
        }
    }

    /// PaddleOCR DB-detector postprocess.
    ///
    /// Canonical pipeline from `ppocr/postprocess/db_postprocess.py`:
    /// binarize → contour → min-area-rect → mean-probability score filter →
    /// polygon dilation (Vatti offset). Returns one [`Quad`] per surviving
    /// text region in source-image coordinates, corners ordered TL→TR→BR→BL.
    ///
    /// Quads are dilated by `config.unclip_ratio` so the recognition stage
    /// gets some ascender/descender slack regardless of crop strategy. The
    /// recognition stage chooses between perspective-warping the quad (Option
    /// B, accurate on skewed text) and cropping the quad's axis-aligned bbox
    /// (Option A, faster) via [`PaddleDetConfig::use_perspective_warp`].
    pub(super) fn extract_boxes(
        probmap: ArrayView2<f32>,
        config: PaddleDetConfig,
        scale_w: f32,
        scale_h: f32,
        orig_w: u32,
        orig_h: u32,
    ) -> Vec<Quad> {
        let (h, w) = (probmap.nrows(), probmap.ncols());
        if h == 0 || w == 0 || orig_w == 0 || orig_h == 0 {
            return Vec::new();
        }

        let mask = binarize_probmap(probmap, config.bin_threshold());
        let contours = find_contours::<i32>(&mask);

        let mut quads: Vec<Quad> = contours
            .into_iter()
            .filter(|c| c.border_type == imageproc::contours::BorderType::Outer)
            .filter_map(|contour| {
                let quad = min_area_rect_quad(&contour.points)?;
                let area = quad_area(&quad);
                if area < f64::from(config.min_area()) {
                    return None;
                }
                let score = quad_mean_probability(probmap, &quad);
                if score < config.box_threshold() {
                    return None;
                }
                let dilated = vatti_offset_quad(&quad, f64::from(config.unclip_ratio()));
                Some(quad_to_source_quad(
                    &dilated, scale_w, scale_h, orig_w, orig_h,
                ))
            })
            .collect();

        // Sort top-to-bottom, then left-to-right with a row tolerance equal to
        // half the shorter row's height. Uses each quad's axis-aligned bbox as
        // a stable ordering key. Keeps reading order roughly stable.
        quads.sort_by(|a, b| {
            let bb_a = a.axis_aligned_bbox();
            let bb_b = b.axis_aligned_bbox();
            match (bb_a, bb_b) {
                (Some(a), Some(b)) => {
                    let row_tol = i32::try_from(a.h.min(b.h) / 2).unwrap_or(i32::MAX);
                    let ay = i32::try_from(a.y).unwrap_or(i32::MAX);
                    let by = i32::try_from(b.y).unwrap_or(i32::MAX);
                    if (ay - by).abs() <= row_tol {
                        a.x.cmp(&b.x)
                    } else {
                        a.y.cmp(&b.y)
                    }
                }
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            }
        });
        quads
    }

    fn binarize_probmap(probmap: ArrayView2<f32>, threshold: f32) -> GrayImage {
        let (h, w) = (probmap.nrows(), probmap.ncols());
        let mut img = GrayImage::from_pixel(w as u32, h as u32, Luma([0u8]));
        for ((y, x), &v) in probmap.indexed_iter() {
            if v >= threshold {
                img.put_pixel(x as u32, y as u32, Luma([255u8]));
            }
        }
        img
    }

    /// Compute the minimum-area rotated rectangle enclosing the contour points.
    /// Returns the four corners as `f64` points, or `None` if the contour is
    /// too small to form a quad. Delegates the rotating-calipers core to
    /// `imageproc::geometry::min_area_rect` after promoting the contour to
    /// `f64` (this avoids the integer-cast assertion paths in imageproc and
    /// keeps the result usable for sub-pixel offsetting).
    fn min_area_rect_quad(points: &[Point<i32>]) -> Option<[Point<f64>; 4]> {
        if points.len() < 2 {
            return None;
        }
        let pts_f64: Vec<Point<f64>> = points
            .iter()
            .map(|p| Point::new(f64::from(p.x), f64::from(p.y)))
            .collect();
        let hull = convex_hull(pts_f64);
        if hull.len() < 3 {
            return None;
        }
        let quad = min_area_rect(&hull);
        Some(quad)
    }

    /// Mean of the probability map inside the (axis-aligned) bounding box of
    /// the quad. PaddleOCR samples inside the rotated polygon mask; this
    /// approximation uses the AABB — equivalent for axis-aligned quads and
    /// pessimistic (slightly lower mean) for rotated ones, which is the right
    /// direction for a confidence threshold.
    fn quad_mean_probability(probmap: ArrayView2<f32>, quad: &[Point<f64>; 4]) -> f32 {
        let (h, w) = (probmap.nrows() as i32, probmap.ncols() as i32);
        let (min_x, max_x, min_y, max_y) = quad_aabb(quad);
        let x0 = min_x.floor().max(0.0) as i32;
        let y0 = min_y.floor().max(0.0) as i32;
        let x1 = (max_x.ceil() as i32).min(w - 1);
        let y1 = (max_y.ceil() as i32).min(h - 1);
        if x1 < x0 || y1 < y0 {
            return 0.0;
        }
        let mut sum = 0.0_f32;
        let mut count = 0_u32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                sum += probmap[[y as usize, x as usize]];
                count += 1;
            }
        }
        if count == 0 { 0.0 } else { sum / count as f32 }
    }

    fn quad_aabb(quad: &[Point<f64>; 4]) -> (f64, f64, f64, f64) {
        let xs = [quad[0].x, quad[1].x, quad[2].x, quad[3].x];
        let ys = [quad[0].y, quad[1].y, quad[2].y, quad[3].y];
        let min_x = xs.iter().copied().fold(f64::INFINITY, f64::min);
        let max_x = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let min_y = ys.iter().copied().fold(f64::INFINITY, f64::min);
        let max_y = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        (min_x, max_x, min_y, max_y)
    }

    /// Shoelace area of a quad. Works for any convex 4-point polygon (CW/CCW).
    fn quad_area(quad: &[Point<f64>; 4]) -> f64 {
        let mut sum = 0.0_f64;
        for i in 0..4 {
            let j = (i + 1) % 4;
            sum += quad[i].x * quad[j].y - quad[j].x * quad[i].y;
        }
        (sum / 2.0).abs()
    }

    /// Simplified Vatti / Clipper-style polygon offset for a convex quad.
    ///
    /// The canonical PaddleOCR formula resolves the Vatti polygon offset via
    /// pyclipper, which would force us to vendor a ~3k-line Clipper port. For
    /// our well-conditioned input (always a convex quad), an equivalent
    /// dilation is to scale each corner outward from the quad's centroid by
    /// `unclip_ratio`. This preserves shape and grows area by `unclip_ratio²`,
    /// which is the property the calling pipeline depends on (the crop has to
    /// contain the entire glyph including ascender/descender slack).
    fn vatti_offset_quad(quad: &[Point<f64>; 4], unclip_ratio: f64) -> [Point<f64>; 4] {
        let cx = (quad[0].x + quad[1].x + quad[2].x + quad[3].x) / 4.0;
        let cy = (quad[0].y + quad[1].y + quad[2].y + quad[3].y) / 4.0;
        [
            Point::new(
                cx + (quad[0].x - cx) * unclip_ratio,
                cy + (quad[0].y - cy) * unclip_ratio,
            ),
            Point::new(
                cx + (quad[1].x - cx) * unclip_ratio,
                cy + (quad[1].y - cy) * unclip_ratio,
            ),
            Point::new(
                cx + (quad[2].x - cx) * unclip_ratio,
                cy + (quad[2].y - cy) * unclip_ratio,
            ),
            Point::new(
                cx + (quad[3].x - cx) * unclip_ratio,
                cy + (quad[3].y - cy) * unclip_ratio,
            ),
        ]
    }

    /// Scale a probmap-space rotated quad into source-image coordinates,
    /// clamped to `[0, orig_w] x [0, orig_h]`, and pack into a [`Quad`]. The
    /// corner ordering is normalised inside [`Quad::new`].
    fn quad_to_source_quad(
        quad: &[Point<f64>; 4],
        scale_w: f32,
        scale_h: f32,
        orig_w: u32,
        orig_h: u32,
    ) -> Quad {
        let sx = f64::from(scale_w);
        let sy = f64::from(scale_h);
        let max_x = f64::from(orig_w);
        let max_y = f64::from(orig_h);
        let project = |p: &Point<f64>| -> (f32, f32) {
            let x = (p.x * sx).clamp(0.0, max_x);
            let y = (p.y * sy).clamp(0.0, max_y);
            (x as f32, y as f32)
        };
        Quad::new([
            project(&quad[0]),
            project(&quad[1]),
            project(&quad[2]),
            project(&quad[3]),
        ])
    }

    /// Option-A fallback: crop the axis-aligned bbox of the rotated quad.
    /// Faster than the perspective warp but `~sqrt(2)x` larger on 45°-rotated
    /// text — the recognition model sees a square crop with substantial
    /// background, which hurts CTC alignment on skewed inputs.
    fn crop_aabb_for_rec(image: &image::RgbImage, quad: &Quad) -> Option<image::RgbImage> {
        let bbox = quad.axis_aligned_bbox()?;
        let w = bbox.w.min(image.width().saturating_sub(bbox.x));
        let h = bbox.h.min(image.height().saturating_sub(bbox.y));
        if w == 0 || h == 0 {
            return None;
        }
        Some(image.view(bbox.x, bbox.y, w, h).to_image())
    }

    /// Option-B canonical path: perspective-warp the rotated quad to an
    /// axis-aligned strip 48px tall (the recognition model's fixed input
    /// height) with width proportional to the quad's aspect ratio.
    ///
    /// The output strip is then handed to the existing [`recognize_crop`]
    /// path, which renormalises and pads to a multiple of 32 — identical
    /// post-processing to the Option-A path.
    fn warp_quad_to_rec_strip(image: &image::RgbImage, quad: &Quad) -> Option<image::RgbImage> {
        let target_h = REC_INPUT_HEIGHT;
        let quad_w = quad.width();
        let quad_h = quad.height();
        if !quad_w.is_finite() || !quad_h.is_finite() || quad_w < 1.0 || quad_h < 1.0 {
            return None;
        }
        let aspect = quad_w / quad_h;
        let raw_w = (f32::from(u16::try_from(target_h).unwrap_or(48)) * aspect).round() as u32;
        let target_w = raw_w.clamp(REC_INPUT_HEIGHT / 2, REC_INPUT_MAX_WIDTH * 4);
        if target_w == 0 {
            return None;
        }
        let matrix = compute_perspective_matrix(quad, target_w as f32, target_h as f32)?;
        let inv = invert_3x3(&matrix)?;
        let warped =
            apply_perspective_warp_bilinear(image, &inv, target_w, target_h);
        Some(warped)
    }

    /// Solve for the 3x3 homography that maps `src_quad` corners to the
    /// axis-aligned target rect of size `target_w x target_h` with corners
    /// `(0,0), (target_w,0), (target_w,target_h), (0,target_h)`.
    ///
    /// Sets up an 8x8 linear system (each src→dst correspondence yields two
    /// equations) and solves via plain Gauss-Jordan elimination — no external
    /// linear algebra dependency. Returns `None` if the system is singular
    /// (degenerate quad: collinear corners). Reference algorithm: OpenCV's
    /// `getPerspectiveTransform`, which builds the same 8x8 matrix.
    ///
    /// Matrix convention: row-major, with M[2][2] fixed at 1. Apply via
    /// `(x', y', w') = M * (x, y, 1)` then `(x'/w', y'/w')`.
    #[allow(clippy::needless_range_loop)] // Gauss-Jordan inner loops are
    // clearer indexed by row/col than via iter()+enumerate(); preserving the
    // textbook form here matters for readability.
    pub(super) fn compute_perspective_matrix(
        src_quad: &Quad,
        target_w: f32,
        target_h: f32,
    ) -> Option<[[f32; 3]; 3]> {
        let src = src_quad.corners();
        let dst: [(f32, f32); 4] = [
            (0.0, 0.0),
            (target_w, 0.0),
            (target_w, target_h),
            (0.0, target_h),
        ];

        // Standard derivation: for each pair (src=(x,y), dst=(u,v)),
        //   u = (h0*x + h1*y + h2) / (h6*x + h7*y + 1)
        //   v = (h3*x + h4*y + h5) / (h6*x + h7*y + 1)
        // Rearranges to:
        //   h0*x + h1*y + h2 - h6*x*u - h7*y*u = u
        //   h3*x + h4*y + h5 - h6*x*v - h7*y*v = v
        // 8 equations in 8 unknowns h0..h7.
        let mut a = [[0.0_f64; 9]; 8];
        for i in 0..4 {
            let (x, y) = (f64::from(src[i].0), f64::from(src[i].1));
            let (u, v) = (f64::from(dst[i].0), f64::from(dst[i].1));
            a[i * 2][0] = x;
            a[i * 2][1] = y;
            a[i * 2][2] = 1.0;
            a[i * 2][6] = -x * u;
            a[i * 2][7] = -y * u;
            a[i * 2][8] = u;

            a[i * 2 + 1][3] = x;
            a[i * 2 + 1][4] = y;
            a[i * 2 + 1][5] = 1.0;
            a[i * 2 + 1][6] = -x * v;
            a[i * 2 + 1][7] = -y * v;
            a[i * 2 + 1][8] = v;
        }

        // Gauss-Jordan with partial pivoting.
        for col in 0..8 {
            let mut pivot = col;
            let mut max_abs = a[col][col].abs();
            for row in (col + 1)..8 {
                if a[row][col].abs() > max_abs {
                    max_abs = a[row][col].abs();
                    pivot = row;
                }
            }
            if max_abs < 1e-12 {
                return None;
            }
            if pivot != col {
                a.swap(pivot, col);
            }
            let pivot_val = a[col][col];
            for j in col..9 {
                a[col][j] /= pivot_val;
            }
            for row in 0..8 {
                if row == col {
                    continue;
                }
                let factor = a[row][col];
                if factor == 0.0 {
                    continue;
                }
                for j in col..9 {
                    a[row][j] -= factor * a[col][j];
                }
            }
        }

        let h: [f64; 8] = [
            a[0][8], a[1][8], a[2][8], a[3][8], a[4][8], a[5][8], a[6][8], a[7][8],
        ];
        Some([
            [h[0] as f32, h[1] as f32, h[2] as f32],
            [h[3] as f32, h[4] as f32, h[5] as f32],
            [h[6] as f32, h[7] as f32, 1.0],
        ])
    }

    /// Invert a 3x3 matrix via the adjugate / determinant. Used to map output
    /// pixels back to source coordinates for backward sampling (the textbook
    /// "inverse warp" approach).
    pub(super) fn invert_3x3(m: &[[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
        let a = f64::from(m[0][0]);
        let b = f64::from(m[0][1]);
        let c = f64::from(m[0][2]);
        let d = f64::from(m[1][0]);
        let e = f64::from(m[1][1]);
        let f = f64::from(m[1][2]);
        let g = f64::from(m[2][0]);
        let h = f64::from(m[2][1]);
        let i = f64::from(m[2][2]);

        let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
        if det.abs() < 1e-12 {
            return None;
        }
        let inv_det = 1.0 / det;
        let inv = [
            [
                ((e * i - f * h) * inv_det) as f32,
                ((c * h - b * i) * inv_det) as f32,
                ((b * f - c * e) * inv_det) as f32,
            ],
            [
                ((f * g - d * i) * inv_det) as f32,
                ((a * i - c * g) * inv_det) as f32,
                ((c * d - a * f) * inv_det) as f32,
            ],
            [
                ((d * h - e * g) * inv_det) as f32,
                ((b * g - a * h) * inv_det) as f32,
                ((a * e - b * d) * inv_det) as f32,
            ],
        ];
        Some(inv)
    }

    /// Backward warp with bilinear interpolation. For each output pixel
    /// `(u, v)`, applies the inverse 3x3 to compute `(x, y)` in the source
    /// image and samples four neighbours. Out-of-bounds samples are treated
    /// as black (the standard PaddleOCR behaviour — text strips never
    /// extend past the image edge in practice because the detector clamps
    /// quads to image bounds).
    pub(super) fn apply_perspective_warp_bilinear(
        src_image: &image::RgbImage,
        inv_matrix: &[[f32; 3]; 3],
        target_w: u32,
        target_h: u32,
    ) -> image::RgbImage {
        let (sw, sh) = (src_image.width() as i32, src_image.height() as i32);
        let mut out = image::RgbImage::new(target_w, target_h);
        for v in 0..target_h {
            for u in 0..target_w {
                let uf = u as f32 + 0.5;
                let vf = v as f32 + 0.5;
                let w_val =
                    inv_matrix[2][0] * uf + inv_matrix[2][1] * vf + inv_matrix[2][2];
                if !w_val.is_finite() || w_val.abs() < 1e-9 {
                    continue;
                }
                let sx = (inv_matrix[0][0] * uf + inv_matrix[0][1] * vf + inv_matrix[0][2])
                    / w_val
                    - 0.5;
                let sy = (inv_matrix[1][0] * uf + inv_matrix[1][1] * vf + inv_matrix[1][2])
                    / w_val
                    - 0.5;
                if !sx.is_finite() || !sy.is_finite() {
                    continue;
                }
                let pixel = sample_bilinear_rgb(src_image, sx, sy, sw, sh);
                out.put_pixel(u, v, pixel);
            }
        }
        out
    }

    fn sample_bilinear_rgb(
        img: &image::RgbImage,
        sx: f32,
        sy: f32,
        sw: i32,
        sh: i32,
    ) -> image::Rgb<u8> {
        let x0 = sx.floor() as i32;
        let y0 = sy.floor() as i32;
        let x1 = x0 + 1;
        let y1 = y0 + 1;
        let fx = sx - x0 as f32;
        let fy = sy - y0 as f32;

        let get = |x: i32, y: i32| -> [f32; 3] {
            if x < 0 || y < 0 || x >= sw || y >= sh {
                return [0.0, 0.0, 0.0];
            }
            let p = img.get_pixel(x as u32, y as u32);
            [f32::from(p.0[0]), f32::from(p.0[1]), f32::from(p.0[2])]
        };

        let p00 = get(x0, y0);
        let p10 = get(x1, y0);
        let p01 = get(x0, y1);
        let p11 = get(x1, y1);

        let w00 = (1.0 - fx) * (1.0 - fy);
        let w10 = fx * (1.0 - fy);
        let w01 = (1.0 - fx) * fy;
        let w11 = fx * fy;

        let r = (p00[0] * w00 + p10[0] * w10 + p01[0] * w01 + p11[0] * w11)
            .round()
            .clamp(0.0, 255.0);
        let g = (p00[1] * w00 + p10[1] * w10 + p01[1] * w01 + p11[1] * w11)
            .round()
            .clamp(0.0, 255.0);
        let b = (p00[2] * w00 + p10[2] * w10 + p01[2] * w01 + p11[2] * w11)
            .round()
            .clamp(0.0, 255.0);
        image::Rgb([r as u8, g as u8, b as u8])
    }

    fn recognize_crop(
        session: &Mutex<Session>,
        vocab: &[String],
        crop: &image::RgbImage,
    ) -> Result<String, OnDeviceOcrError> {
        let (cw, ch) = (crop.width(), crop.height());
        if cw == 0 || ch == 0 {
            return Ok(String::new());
        }
        let aspect = cw as f32 / ch as f32;
        let target_h = REC_INPUT_HEIGHT;
        let target_w_raw = (target_h as f32 * aspect).ceil() as u32;
        let target_w = target_w_raw.clamp(REC_INPUT_HEIGHT / 2, REC_INPUT_MAX_WIDTH);
        let padded_w = target_w.div_ceil(32) * 32;

        let resized = image::imageops::resize(
            crop,
            target_w,
            target_h,
            image::imageops::FilterType::Triangle,
        );

        let mut tensor: Array4<f32> = Array::zeros((1, 3, target_h as usize, padded_w as usize));
        for y in 0..target_h {
            for x in 0..target_w {
                let p = resized.get_pixel(x, y);
                let [r, g, b] = p.0;
                tensor[[0, 0, y as usize, x as usize]] = r as f32 / 127.5 - 1.0;
                tensor[[0, 1, y as usize, x as usize]] = g as f32 / 127.5 - 1.0;
                tensor[[0, 2, y as usize, x as usize]] = b as f32 / 127.5 - 1.0;
            }
        }

        let mut session = session.lock();
        let input_name = session
            .inputs()
            .first()
            .map(|i| i.name().to_owned())
            .ok_or_else(|| OnDeviceOcrError::Backend("rec: model has no inputs".into()))?;
        let output_name = session
            .outputs()
            .first()
            .map(|o| o.name().to_owned())
            .ok_or_else(|| OnDeviceOcrError::Backend("rec: model has no outputs".into()))?;
        let tensor_ref = TensorRef::from_array_view(tensor.view())
            .map_err(|e| OnDeviceOcrError::Backend(format!("rec input: {e}")))?;

        let outputs = session
            .run(ort::inputs![input_name => tensor_ref])
            .map_err(|e| OnDeviceOcrError::Backend(format!("rec run: {e}")))?;
        let value = outputs.get(&output_name).ok_or_else(|| {
            OnDeviceOcrError::Backend(format!("rec: missing output {output_name}"))
        })?;
        let logits = value
            .try_extract_array::<f32>()
            .map_err(|e| OnDeviceOcrError::Backend(format!("rec extract: {e}")))?
            .into_owned();
        drop(outputs);
        drop(session);

        let dims = logits.shape();
        let (timesteps, classes) = match dims {
            [1, t, c] => (*t, *c),
            other => {
                return Err(OnDeviceOcrError::Backend(format!(
                    "unexpected rec output shape {other:?}"
                )));
            }
        };

        let logits_view = logits
            .view()
            .into_dimensionality::<ndarray::Ix3>()
            .map_err(|e| OnDeviceOcrError::Backend(format!("rec reshape: {e}")))?;

        let mut argmax: Vec<usize> = Vec::with_capacity(timesteps);
        for t in 0..timesteps {
            let mut best = 0usize;
            let mut best_v = f32::NEG_INFINITY;
            for c in 0..classes {
                let v = logits_view[[0, t, c]];
                if v > best_v {
                    best_v = v;
                    best = c;
                }
            }
            argmax.push(best);
        }

        Ok(ctc_greedy_decode(&argmax, vocab))
    }

    fn ctc_greedy_decode(indices: &[usize], vocab: &[String]) -> String {
        let mut out = String::new();
        let mut prev = usize::MAX;
        for &idx in indices {
            if idx == prev {
                continue;
            }
            prev = idx;
            if idx == 0 {
                continue;
            }
            if let Some(ch) = vocab.get(idx) {
                out.push_str(ch);
            }
        }
        out
    }

    #[cfg(test)]
    #[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    mod tests {
        use super::*;

        #[test]
        fn ctc_greedy_collapses_duplicates_and_removes_blank() {
            // vocab[0] = blank, vocab[1..] = real chars
            let vocab: Vec<String> = vec![
                "<blank>".to_owned(),
                "a".to_owned(),
                "b".to_owned(),
                "c".to_owned(),
            ];
            // Sequence: a a blank a b b c blank c
            //   -> dup-collapse: a blank a b c blank c
            //   -> strip blanks: a a b c c
            //
            // The blank between adjacent identical labels (a, blank, a) is
            // what lets CTC emit the same character twice — that's the whole
            // point of the blank token.
            let indices = vec![1, 1, 0, 1, 2, 2, 3, 0, 3];
            let out = ctc_greedy_decode(&indices, &vocab);
            assert_eq!(out, "aabcc");
        }

        #[test]
        fn ctc_greedy_empty_input_returns_empty_string() {
            let vocab = vec!["<blank>".to_owned(), "x".to_owned()];
            assert_eq!(ctc_greedy_decode(&[], &vocab), "");
        }

        #[test]
        fn ctc_greedy_unknown_index_is_skipped() {
            let vocab = vec!["<blank>".to_owned(), "a".to_owned()];
            // Index 99 is out of vocab range — must not panic.
            let out = ctc_greedy_decode(&[1, 99, 1], &vocab);
            assert_eq!(out, "aa");
        }

        #[test]
        fn parse_dict_prepends_blank_token() {
            let raw = b"a\nb\nc\n";
            let vocab = parse_dict(raw);
            assert_eq!(vocab[0], "<blank>");
            assert_eq!(vocab[1], "a");
            assert_eq!(vocab[2], "b");
            assert_eq!(vocab[3], "c");
            // Trailing blank-line entry is preserved (CRNN models often
            // append space) — assert it parses without dropping characters.
            assert!(vocab.len() >= 4);
        }

        // ---- DB postprocess tests ----------------------------------------

        fn quad_side_lengths(quad: &[Point<f64>; 4]) -> [f64; 4] {
            let mut out = [0.0; 4];
            for i in 0..4 {
                let j = (i + 1) % 4;
                let dx = quad[i].x - quad[j].x;
                let dy = quad[i].y - quad[j].y;
                out[i] = (dx * dx + dy * dy).sqrt();
            }
            out
        }

        #[test]
        fn paddle_det_config_defaults_match_paddleocr() {
            let cfg = PaddleDetConfig::default();
            assert!((cfg.bin_threshold() - 0.3).abs() < 1e-6);
            assert!((cfg.box_threshold() - 0.6).abs() < 1e-6);
            assert!((cfg.unclip_ratio() - 1.5).abs() < 1e-6);
            assert!((cfg.min_area() - 10.0).abs() < 1e-6);
            // Option B (perspective warp) is the default — canonical PaddleOCR.
            assert!(cfg.use_perspective_warp());
        }

        #[test]
        fn paddle_det_config_rejects_out_of_range() {
            assert_eq!(
                PaddleDetConfig::new(-0.1, 0.6, 1.5, 10.0, true).unwrap_err(),
                PaddleDetConfigError::BinThresholdOutOfRange
            );
            assert_eq!(
                PaddleDetConfig::new(0.3, 1.5, 1.5, 10.0, true).unwrap_err(),
                PaddleDetConfigError::BoxThresholdOutOfRange
            );
            assert_eq!(
                PaddleDetConfig::new(0.3, 0.6, 0.5, 10.0, true).unwrap_err(),
                PaddleDetConfigError::UnclipRatioOutOfRange
            );
            assert_eq!(
                PaddleDetConfig::new(0.3, 0.6, 3.5, 10.0, true).unwrap_err(),
                PaddleDetConfigError::UnclipRatioOutOfRange
            );
            assert_eq!(
                PaddleDetConfig::new(0.3, 0.6, 1.5, -1.0, true).unwrap_err(),
                PaddleDetConfigError::MinAreaNegative
            );
        }

        #[test]
        fn paddle_det_config_accepts_disabled_warp() {
            let cfg = PaddleDetConfig::new(0.3, 0.6, 1.5, 10.0, false).unwrap();
            assert!(!cfg.use_perspective_warp());
        }

        #[test]
        fn min_area_rect_axis_aligned_square() {
            // 10x10 axis-aligned square at the origin.
            let pts = vec![
                Point::new(0_i32, 0),
                Point::new(10, 0),
                Point::new(10, 10),
                Point::new(0, 10),
            ];
            let quad = min_area_rect_quad(&pts).expect("quad");
            let sides = quad_side_lengths(&quad);
            for side in sides {
                assert!(
                    (side - 10.0).abs() < 1.5,
                    "expected side ~10, got {side} (sides={sides:?})"
                );
            }
        }

        #[test]
        fn min_area_rect_rotated_square() {
            // A square with side length 10 rotated 45° about the origin. The
            // axis-aligned bounding box of these corners is ~14.14 x ~14.14,
            // but the *min-area* rect must recover the original 10x10.
            //
            // Square corners (before rotation): (0,0),(10,0),(10,10),(0,10).
            // After 45° rotation about origin:
            //   (0,0)
            //   (10/sqrt(2),  10/sqrt(2))      ≈ (7.07,  7.07)
            //   (0,           20/sqrt(2))      ≈ (0,    14.14)
            //   (-10/sqrt(2), 10/sqrt(2))      ≈ (-7.07, 7.07)
            // We shift x to keep contour coords non-negative.
            let s = 10.0_f64 / 2_f64.sqrt();
            let shift: i32 = 8;
            let pts: Vec<Point<i32>> = vec![
                Point::new(shift, 0),
                Point::new(shift + s.round() as i32, s.round() as i32),
                Point::new(shift, (2.0 * s).round() as i32),
                Point::new(shift - s.round() as i32, s.round() as i32),
            ];
            let quad = min_area_rect_quad(&pts).expect("quad");
            let sides = quad_side_lengths(&quad);
            // All four sides should be ~10 (the original square's edge),
            // *not* ~14.14 (the axis-aligned bbox).
            for side in sides {
                assert!(
                    (side - 10.0).abs() < 2.0,
                    "expected side ~10 (not 14.14), got {side} (sides={sides:?})"
                );
            }
            let area = quad_area(&quad);
            assert!(
                (area - 100.0).abs() < 25.0,
                "expected area ~100, got {area}"
            );
        }

        #[test]
        fn vatti_offset_expands_box() {
            // 10x10 axis-aligned box centred at (5,5). Apply 1.5x offset.
            // Per the simplified centroid-scale formulation, the new quad
            // should have area ≈ 1.5² × original = 2.25 × 100 = 225.
            let quad = [
                Point::new(0.0_f64, 0.0),
                Point::new(10.0, 0.0),
                Point::new(10.0, 10.0),
                Point::new(0.0, 10.0),
            ];
            let dilated = vatti_offset_quad(&quad, 1.5);
            let area_before = quad_area(&quad);
            let area_after = quad_area(&dilated);
            assert!(
                (area_before - 100.0).abs() < 1e-6,
                "original area: {area_before}"
            );
            let ratio = area_after / area_before;
            assert!(
                (ratio - 2.25).abs() < 0.05,
                "expected area ratio ~2.25, got {ratio} (dilated area={area_after})"
            );
        }

        #[test]
        fn extract_boxes_returns_empty_on_blank_probmap() {
            let probmap = ndarray::Array2::<f32>::zeros((40, 40));
            let cfg = PaddleDetConfig::default();
            let boxes = extract_boxes(probmap.view(), cfg, 1.0, 1.0, 40, 40);
            assert!(boxes.is_empty(), "blank probmap yielded {boxes:?}");
        }

        #[test]
        fn extract_boxes_finds_single_blob() {
            // 60x60 probmap with a 20x10 hot rectangle at (10,20)..(30,30).
            let h = 60_usize;
            let w = 60_usize;
            let mut data = vec![0.0_f32; h * w];
            for y in 20..30 {
                for x in 10..30 {
                    data[y * w + x] = 0.95;
                }
            }
            let probmap = ndarray::Array2::from_shape_vec((h, w), data).unwrap();
            let cfg = PaddleDetConfig::default();
            let quads = extract_boxes(probmap.view(), cfg, 1.0, 1.0, 60, 60);
            assert_eq!(
                quads.len(),
                1,
                "expected 1 quad, got {}: {quads:?}",
                quads.len()
            );
            let b = quads[0].axis_aligned_bbox().expect("non-empty aabb");
            // After 1.5x dilation the AABB should comfortably contain the
            // original 20x10 region but stay within image bounds.
            assert!(
                b.x <= 10 && b.y <= 20,
                "box origin {:?} doesn't cover region",
                (b.x, b.y),
            );
            assert!(
                b.x + b.w >= 30 && b.y + b.h >= 30,
                "box extent {:?} doesn't cover region",
                (b.x + b.w, b.y + b.h),
            );
        }

        #[test]
        fn extract_boxes_drops_low_score_boxes() {
            // Two hot blobs: one at confidence 0.95 (passes box_threshold),
            // one at 0.4 (below the 0.6 default box_threshold).
            let h = 80_usize;
            let w = 80_usize;
            let mut data = vec![0.0_f32; h * w];
            for y in 10..20 {
                for x in 10..30 {
                    data[y * w + x] = 0.95;
                }
            }
            for y in 50..60 {
                for x in 50..70 {
                    // 0.4 is above bin_threshold (0.3) so it forms a contour,
                    // but below box_threshold (0.6) so it must be culled.
                    data[y * w + x] = 0.4;
                }
            }
            let probmap = ndarray::Array2::from_shape_vec((h, w), data).unwrap();
            let cfg = PaddleDetConfig::default();
            let quads = extract_boxes(probmap.view(), cfg, 1.0, 1.0, 80, 80);
            assert_eq!(
                quads.len(),
                1,
                "expected only the high-score quad, got {quads:?}"
            );
            let b = quads[0].axis_aligned_bbox().expect("non-empty aabb");
            // Confirm the surviving box is the upper one (y ~ 10..20), not
            // the low-score lower one.
            assert!(b.y < 30, "wrong box survived: {b:?}");
        }

        // ---- Corner ordering ---------------------------------------------

        fn approx_eq_pt(a: (f32, f32), b: (f32, f32), tol: f32) -> bool {
            (a.0 - b.0).abs() < tol && (a.1 - b.1).abs() < tol
        }

        #[test]
        fn order_corners_axis_aligned_square() {
            // Provide corners in scrambled order — TL→TR→BR→BL is the
            // expected output regardless of input permutation.
            let scrambled = [(10.0, 10.0), (0.0, 0.0), (10.0, 0.0), (0.0, 10.0)];
            let ordered = order_corners_clockwise(scrambled);
            assert!(approx_eq_pt(ordered[0], (0.0, 0.0), 0.01)); // TL
            assert!(approx_eq_pt(ordered[1], (10.0, 0.0), 0.01)); // TR
            assert!(approx_eq_pt(ordered[2], (10.0, 10.0), 0.01)); // BR
            assert!(approx_eq_pt(ordered[3], (0.0, 10.0), 0.01)); // BL
        }

        #[test]
        fn order_corners_30_degree_rotated_rect() {
            // 40x10 rectangle rotated 30° about its centroid (50, 50).
            // The PaddleOCR ordering rule is "sort by y, then x within
            // top/bottom" — this is a visual ordering, NOT a semantic
            // ordering of the original corners. For a 30°-rotated rect,
            // the algorithm reassigns labels based on which corner ends up
            // visually highest/lowest.
            //
            // What matters: (1) ordering is deterministic across scrambled
            // inputs, (2) the resulting corners form a valid CW polygon
            // with edge lengths matching the original rectangle.
            let c = (50.0_f32, 50.0_f32);
            let theta = 30.0_f32.to_radians();
            let (s, co) = (theta.sin(), theta.cos());
            let rot = |(x, y): (f32, f32)| -> (f32, f32) {
                (x * co - y * s + c.0, x * s + y * co + c.1)
            };
            let raw = [
                rot((-20.0, -5.0)),
                rot((20.0, -5.0)),
                rot((20.0, 5.0)),
                rot((-20.0, 5.0)),
            ];
            // Two scrambled permutations must produce identical orderings.
            let scrambled_a = [raw[2], raw[0], raw[3], raw[1]];
            let scrambled_b = [raw[3], raw[1], raw[0], raw[2]];
            let ord_a = order_corners_clockwise(scrambled_a);
            let ord_b = order_corners_clockwise(scrambled_b);
            for i in 0..4 {
                assert!(
                    approx_eq_pt(ord_a[i], ord_b[i], 1e-4),
                    "non-deterministic: ord_a[{i}]={:?}, ord_b[{i}]={:?}",
                    ord_a[i],
                    ord_b[i]
                );
            }
            // TL.y <= TR.y, BL.y >= TL.y (algorithm invariant: top pair
            // comes before bottom pair after sort).
            assert!(ord_a[0].1 <= ord_a[3].1, "TL above BL");
            assert!(ord_a[1].1 <= ord_a[2].1, "TR above BR");
            // TL.x <= TR.x and BL.x <= BR.x by construction.
            assert!(ord_a[0].0 <= ord_a[1].0, "TL left of TR");
            assert!(ord_a[3].0 <= ord_a[2].0, "BL left of BR");
            // The polygon must still have side lengths consistent with the
            // original 40x10 rectangle — two long sides ~40, two short ~10.
            let sides = [
                point_distance(ord_a[0], ord_a[1]),
                point_distance(ord_a[1], ord_a[2]),
                point_distance(ord_a[2], ord_a[3]),
                point_distance(ord_a[3], ord_a[0]),
            ];
            let mut sorted_sides = sides;
            sorted_sides.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            assert!(
                (sorted_sides[0] - 10.0).abs() < 1.0 && (sorted_sides[1] - 10.0).abs() < 1.0,
                "short sides should be ~10, got {sorted_sides:?}"
            );
            assert!(
                (sorted_sides[2] - 40.0).abs() < 1.0 && (sorted_sides[3] - 40.0).abs() < 1.0,
                "long sides should be ~40, got {sorted_sides:?}"
            );
        }

        #[test]
        fn order_corners_45_degree_rotated_square() {
            // 10x10 square rotated 45° about origin, then translated. After
            // rotation, corners form a diamond — one corner at top, one at
            // bottom, two on the sides at equal y.
            //
            // KNOWN CAVEAT (documented in [`order_corners_clockwise`]): at
            // exactly 45° the y-then-x sort places the two equal-y corners in
            // positions sorted[1] and sorted[2], so the "top half" no longer
            // contains the visually topmost corner — labels flip. The output
            // is still deterministic and forms a valid polygon, which is what
            // the perspective warp downstream actually requires.
            let c = (20.0_f32, 20.0_f32);
            let theta = 45.0_f32.to_radians();
            let (s, co) = (theta.sin(), theta.cos());
            let rot = |(x, y): (f32, f32)| -> (f32, f32) {
                (x * co - y * s + c.0, x * s + y * co + c.1)
            };
            let raw = [
                rot((-5.0, -5.0)),
                rot((5.0, -5.0)),
                rot((5.0, 5.0)),
                rot((-5.0, 5.0)),
            ];
            let ordered = order_corners_clockwise(raw);
            // (1) Deterministic: idempotent under reordering.
            let ordered_again = order_corners_clockwise(ordered);
            for i in 0..4 {
                assert!(approx_eq_pt(ordered[i], ordered_again[i], 1e-4));
            }
            // (2) Within "top half" (indices 0..2) TL.x <= TR.x.
            assert!(ordered[0].0 <= ordered[1].0);
            // (3) Within "bottom half" (indices 2..4) BL.x <= BR.x.
            assert!(ordered[3].0 <= ordered[2].0);
            // (4) All sides should still measure ~10 (the original square's
            // edge length). This proves the polygon shape is preserved even
            // if the labels are rotated.
            for i in 0..4 {
                let j = (i + 1) % 4;
                let side = point_distance(ordered[i], ordered[j]);
                assert!(
                    (side - 10.0).abs() < 1.0,
                    "side {i}-{j} = {side}, expected ~10"
                );
            }
        }

        // ---- Quad helpers ------------------------------------------------

        #[test]
        fn quad_width_height_match_axis_aligned() {
            let q = Quad::new([
                (0.0, 0.0),
                (40.0, 0.0),
                (40.0, 10.0),
                (0.0, 10.0),
            ]);
            assert!((q.width() - 40.0).abs() < 0.01);
            assert!((q.height() - 10.0).abs() < 0.01);
        }

        #[test]
        fn quad_axis_aligned_bbox_clamps_to_image_bounds() {
            let q = Quad::new([
                (-5.0, -5.0),
                (50.0, -5.0),
                (50.0, 30.0),
                (-5.0, 30.0),
            ]);
            let bbox = q.axis_aligned_bbox().expect("non-empty");
            assert_eq!(bbox.x, 0);
            assert_eq!(bbox.y, 0);
        }

        // ---- Perspective matrix ------------------------------------------

        #[test]
        fn compute_perspective_matrix_axis_aligned() {
            // Source == target: matrix should be (approximately) identity.
            let src = Quad::from_ordered([
                (0.0, 0.0),
                (100.0, 0.0),
                (100.0, 50.0),
                (0.0, 50.0),
            ]);
            let m = compute_perspective_matrix(&src, 100.0, 50.0).expect("matrix");
            assert!((m[0][0] - 1.0).abs() < 1e-3, "M[0][0] = {}", m[0][0]);
            assert!((m[1][1] - 1.0).abs() < 1e-3, "M[1][1] = {}", m[1][1]);
            assert!(m[0][1].abs() < 1e-3);
            assert!(m[1][0].abs() < 1e-3);
            assert!(m[0][2].abs() < 1e-3);
            assert!(m[1][2].abs() < 1e-3);
            assert!(m[2][0].abs() < 1e-3);
            assert!(m[2][1].abs() < 1e-3);
        }

        #[test]
        fn compute_perspective_matrix_scaled() {
            // 200x100 src → 100x50 target: matrix should be diag(0.5, 0.5).
            let src = Quad::from_ordered([
                (0.0, 0.0),
                (200.0, 0.0),
                (200.0, 100.0),
                (0.0, 100.0),
            ]);
            let m = compute_perspective_matrix(&src, 100.0, 50.0).expect("matrix");
            assert!((m[0][0] - 0.5).abs() < 1e-3);
            assert!((m[1][1] - 0.5).abs() < 1e-3);
        }

        #[test]
        fn perspective_matrix_maps_corners_exactly() {
            // The matrix must map each src corner to its target corner.
            let src = Quad::from_ordered([
                (10.0, 20.0),
                (110.0, 30.0),
                (105.0, 80.0),
                (5.0, 70.0),
            ]);
            let tw = 200.0_f32;
            let th = 50.0_f32;
            let m = compute_perspective_matrix(&src, tw, th).expect("matrix");
            let apply = |x: f32, y: f32| -> (f32, f32) {
                let w = m[2][0] * x + m[2][1] * y + m[2][2];
                (
                    (m[0][0] * x + m[0][1] * y + m[0][2]) / w,
                    (m[1][0] * x + m[1][1] * y + m[1][2]) / w,
                )
            };
            let expected = [(0.0, 0.0), (tw, 0.0), (tw, th), (0.0, th)];
            for (i, (sx, sy)) in src.corners().iter().enumerate() {
                let (mx, my) = apply(*sx, *sy);
                let (ex, ey) = expected[i];
                assert!(
                    (mx - ex).abs() < 0.1 && (my - ey).abs() < 0.1,
                    "corner {i}: got ({mx},{my}), expected ({ex},{ey})"
                );
            }
        }

        #[test]
        fn perspective_warp_identity() {
            // A solid red 32x16 source image, src_quad == target rect.
            // Warp should reproduce the source exactly (within rounding).
            let mut src = image::RgbImage::new(32, 16);
            for px in src.pixels_mut() {
                *px = image::Rgb([200, 50, 100]);
            }
            let quad = Quad::from_ordered([
                (0.0, 0.0),
                (32.0, 0.0),
                (32.0, 16.0),
                (0.0, 16.0),
            ]);
            let m = compute_perspective_matrix(&quad, 32.0, 16.0).expect("matrix");
            let inv = invert_3x3(&m).expect("invert");
            let warped = apply_perspective_warp_bilinear(&src, &inv, 32, 16);
            // Sample the centre — must match the source colour exactly
            // (every pixel is identical, so bilinear is exact).
            let centre = warped.get_pixel(16, 8);
            assert_eq!(centre.0, [200, 50, 100]);
        }

        #[test]
        fn perspective_warp_rotated_text_centre_lands_correctly() {
            // Construct a 100x100 image with a known marker at the rotated
            // centroid of a 30° quad. After warp, the marker should land in
            // the centre of the output strip.
            let mut src = image::RgbImage::new(100, 100);
            // Centre of source = (50, 50); paint a 3x3 yellow patch there.
            for dy in -1..=1_i32 {
                for dx in -1..=1_i32 {
                    let x = (50 + dx) as u32;
                    let y = (50 + dy) as u32;
                    src.put_pixel(x, y, image::Rgb([255, 255, 0]));
                }
            }
            // 30°-rotated 40x10 quad centred at (50, 50).
            let theta = 30.0_f32.to_radians();
            let (s, co) = (theta.sin(), theta.cos());
            let rot = |(x, y): (f32, f32)| -> (f32, f32) {
                (x * co - y * s + 50.0, x * s + y * co + 50.0)
            };
            let quad = Quad::new([
                rot((-20.0, -5.0)),
                rot((20.0, -5.0)),
                rot((20.0, 5.0)),
                rot((-20.0, 5.0)),
            ]);
            let target_w = 80_u32;
            let target_h = 20_u32;
            let m = compute_perspective_matrix(&quad, target_w as f32, target_h as f32)
                .expect("matrix");
            let inv = invert_3x3(&m).expect("invert");
            let warped = apply_perspective_warp_bilinear(&src, &inv, target_w, target_h);
            // Centre output pixel should sample the source's centroid →
            // yellow. Check the channel sums to confirm the patch landed
            // approximately at output centre.
            let centre_px = warped.get_pixel(target_w / 2, target_h / 2);
            assert!(
                centre_px.0[0] > 200 && centre_px.0[1] > 200 && centre_px.0[2] < 60,
                "expected yellow at centre, got {:?}",
                centre_px.0
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod adapter_tests {
    use super::*;

    #[test]
    fn primary_language_is_stored() {
        let lang = LanguageCode::new("ja").unwrap();
        let ocr = PaddleOnnxOcr::new(&lang, None).unwrap();
        assert_eq!(ocr.languages(), &["ja".to_owned()]);
    }

    #[test]
    fn primary_language_lowercases_through_value_object() {
        let lang = LanguageCode::new("JA-JP").unwrap();
        let ocr = PaddleOnnxOcr::new(&lang, None).unwrap();
        assert_eq!(ocr.languages(), &["ja-jp".to_owned()]);
    }
}
