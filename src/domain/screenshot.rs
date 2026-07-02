use crate::domain::error::DomainError;

#[derive(Debug, Clone)]
pub struct Screenshot {
    png_bytes: Vec<u8>,
    width: u32,
    height: u32,
}

impl Screenshot {
    pub fn new(png_bytes: Vec<u8>, width: u32, height: u32) -> Result<Self, DomainError> {
        if png_bytes.is_empty() {
            return Err(DomainError::ScreenshotEmpty);
        }
        if width == 0 {
            return Err(DomainError::ScreenshotZeroWidth);
        }
        if height == 0 {
            return Err(DomainError::ScreenshotZeroHeight);
        }
        Ok(Self {
            png_bytes,
            width,
            height,
        })
    }

    pub fn png_bytes(&self) -> &[u8] {
        &self.png_bytes
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn accepts_non_empty_bytes_and_positive_dimensions() {
        let s = Screenshot::new(vec![1, 2, 3, 4], 100, 50).unwrap();
        assert_eq!(s.width(), 100);
        assert_eq!(s.height(), 50);
        assert_eq!(s.png_bytes(), &[1, 2, 3, 4]);
    }

    #[test]
    fn rejects_empty_bytes() {
        assert!(matches!(
            Screenshot::new(vec![], 100, 50),
            Err(DomainError::ScreenshotEmpty)
        ));
    }

    #[test]
    fn rejects_zero_width() {
        assert!(matches!(
            Screenshot::new(vec![1], 0, 50),
            Err(DomainError::ScreenshotZeroWidth)
        ));
    }

    #[test]
    fn rejects_zero_height() {
        assert!(matches!(
            Screenshot::new(vec![1], 100, 0),
            Err(DomainError::ScreenshotZeroHeight)
        ));
    }
}
