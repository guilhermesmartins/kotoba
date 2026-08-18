pub struct UploadImage {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
}

impl UploadImage {
    /// The capture goes to the model exactly as taken. It used to be
    /// downscaled to save image tokens, which made small dialogue text
    /// unreadable to the vision model — full resolution is deliberate.
    pub fn from_png(png_bytes: &[u8]) -> Self {
        Self {
            bytes: png_bytes.to_vec(),
            mime: "image/png",
        }
    }

    pub fn data_url(&self) -> String {
        use base64::{Engine, engine::general_purpose::STANDARD as B64};
        format!("data:{};base64,{}", self.mime, B64.encode(&self.bytes))
    }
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
    fn capture_is_sent_at_full_resolution() {
        let png = png_of(3840, 2160);
        let upload = UploadImage::from_png(&png);

        assert_eq!(upload.mime, "image/png");
        let decoded = image::load_from_memory(&upload.bytes).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (3840, 2160));
    }

    #[test]
    fn data_url_carries_the_encoded_mime() {
        let upload = UploadImage::from_png(&png_of(64, 64));
        assert!(upload.data_url().starts_with("data:image/png;base64,"));
    }
}
