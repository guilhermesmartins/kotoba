use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;

/// Vision models rescale the image to roughly this on the long edge before
/// inference, so a full retina capture spends upload latency on pixels the
/// model never sees. A 5K frame is several megabytes of PNG; the same frame
/// at 1536px of JPEG is a couple of hundred kilobytes.
const MAX_EDGE: u32 = 1536;
const JPEG_QUALITY: u8 = 82;

pub struct UploadImage {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
}

impl UploadImage {
    /// Re-encode a capture for the wire. Anything that goes wrong falls back
    /// to the original PNG — a slow translation beats a failed one.
    pub fn from_png(png_bytes: &[u8]) -> Self {
        downscaled_jpeg(png_bytes).unwrap_or_else(|| Self {
            bytes: png_bytes.to_vec(),
            mime: "image/png",
        })
    }

    pub fn data_url(&self) -> String {
        use base64::{Engine, engine::general_purpose::STANDARD as B64};
        format!("data:{};base64,{}", self.mime, B64.encode(&self.bytes))
    }
}

fn downscaled_jpeg(png_bytes: &[u8]) -> Option<UploadImage> {
    let img = image::load_from_memory(png_bytes).ok()?;
    let resized = if img.width().max(img.height()) > MAX_EDGE {
        img.resize(MAX_EDGE, MAX_EDGE, FilterType::CatmullRom)
    } else {
        img
    };
    let rgb = resized.to_rgb8();

    let mut bytes = Vec::new();
    {
        let mut encoder = JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY);
        encoder
            .encode(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                image::ExtendedColorType::Rgb8,
            )
            .ok()?;
    }
    Some(UploadImage {
        bytes,
        mime: "image/jpeg",
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use image::{ImageFormat, RgbaImage};

    fn png_of(width: u32, height: u32) -> Vec<u8> {
        let mut img = RgbaImage::new(width, height);
        // Noise, so the PNG does not compress down to nothing and the size
        // comparison stays meaningful.
        for (x, y, px) in img.enumerate_pixels_mut() {
            *px = image::Rgba([(x % 251) as u8, (y % 253) as u8, ((x ^ y) % 247) as u8, 255]);
        }
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut out), ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn oversized_capture_is_downscaled_to_jpeg() {
        let png = png_of(3840, 2160);
        let upload = UploadImage::from_png(&png);

        assert_eq!(upload.mime, "image/jpeg");
        assert!(
            upload.bytes.len() < png.len(),
            "upload {} was not smaller than source {}",
            upload.bytes.len(),
            png.len()
        );

        let decoded = image::load_from_memory(&upload.bytes).unwrap();
        assert_eq!(decoded.width().max(decoded.height()), MAX_EDGE);
    }

    #[test]
    fn aspect_ratio_survives_the_downscale() {
        let png = png_of(3840, 2160);
        let decoded = image::load_from_memory(&UploadImage::from_png(&png).bytes).unwrap();
        let source = 3840.0 / 2160.0;
        let got = f64::from(decoded.width()) / f64::from(decoded.height());
        assert!((source - got).abs() < 0.01, "aspect drifted to {got}");
    }

    #[test]
    fn small_capture_keeps_its_dimensions() {
        let png = png_of(800, 600);
        let decoded = image::load_from_memory(&UploadImage::from_png(&png).bytes).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (800, 600));
    }

    #[test]
    fn undecodable_bytes_fall_back_to_the_original_png() {
        let upload = UploadImage::from_png(b"not an image");
        assert_eq!(upload.mime, "image/png");
        assert_eq!(upload.bytes, b"not an image");
    }

    #[test]
    fn data_url_carries_the_encoded_mime() {
        let upload = UploadImage::from_png(&png_of(64, 64));
        assert!(upload.data_url().starts_with("data:image/jpeg;base64,"));
    }
}
