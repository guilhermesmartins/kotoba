use image_hasher::{HasherConfig, ImageHash};

use crate::ports::perceptual_hasher::{HashError, PerceptualHash, PerceptualHasher};

pub struct PHashHasher {
    config: HasherConfig,
}

impl PHashHasher {
    pub fn new() -> Self {
        Self {
            config: HasherConfig::new()
                .hash_size(8, 8)
                .hash_alg(image_hasher::HashAlg::Mean),
        }
    }
}

impl Default for PHashHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl PerceptualHasher for PHashHasher {
    fn hash(&self, png_bytes: &[u8]) -> Result<PerceptualHash, HashError> {
        let img = image::load_from_memory(png_bytes)
            .map_err(|e| HashError::Decode(format!("load image: {e}")))?;
        let hasher = self.config.to_hasher();
        let hash = hasher.hash_image(&img);
        Ok(PerceptualHash::from_bytes(hash.as_bytes().to_vec()))
    }

    fn distance(&self, a: &PerceptualHash, b: &PerceptualHash) -> Result<u32, HashError> {
        if a.as_bytes().len() != b.as_bytes().len() {
            return Err(HashError::LengthMismatch {
                a: a.as_bytes().len(),
                b: b.as_bytes().len(),
            });
        }
        let ha = ImageHash::<Vec<u8>>::from_bytes(a.as_bytes())
            .map_err(|e| HashError::Backend(format!("hash A: {e:?}")))?;
        let hb = ImageHash::<Vec<u8>>::from_bytes(b.as_bytes())
            .map_err(|e| HashError::Backend(format!("hash B: {e:?}")))?;
        Ok(ha.dist(&hb))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};
    use std::io::Cursor;

    fn solid_png(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
        let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_pixel(width, height, Rgb(color));
        let mut bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    fn left_half_white_png(width: u32, height: u32) -> Vec<u8> {
        let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(width, height, |x, _| {
            if x < width / 2 {
                Rgb([255, 255, 255])
            } else {
                Rgb([0, 0, 0])
            }
        });
        let mut bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    fn top_half_white_png(width: u32, height: u32) -> Vec<u8> {
        let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(width, height, |_, y| {
            if y < height / 2 {
                Rgb([255, 255, 255])
            } else {
                Rgb([0, 0, 0])
            }
        });
        let mut bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn identical_images_have_zero_distance() {
        let h = PHashHasher::new();
        let a = h.hash(&solid_png(64, 64, [128, 128, 128])).unwrap();
        let b = h.hash(&solid_png(64, 64, [128, 128, 128])).unwrap();
        assert_eq!(h.distance(&a, &b).unwrap(), 0);
    }

    #[test]
    fn different_patterns_have_nonzero_distance() {
        let h = PHashHasher::new();
        let a = h.hash(&left_half_white_png(64, 64)).unwrap();
        let b = h.hash(&top_half_white_png(64, 64)).unwrap();
        assert!(h.distance(&a, &b).unwrap() > 0);
    }

    #[test]
    fn rejects_garbage_bytes() {
        let h = PHashHasher::new();
        let result = h.hash(b"not-a-png");
        assert!(matches!(result, Err(HashError::Decode(_))));
    }
}
