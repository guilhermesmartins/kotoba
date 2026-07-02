use crate::domain::error::DomainError;

#[derive(Debug, Clone)]
pub struct OverlayFrame {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

impl OverlayFrame {
    pub fn new(rgba: Vec<u8>, width: u32, height: u32) -> Result<Self, DomainError> {
        if width == 0 {
            return Err(DomainError::OverlayFrameZeroWidth);
        }
        if height == 0 {
            return Err(DomainError::OverlayFrameZeroHeight);
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .unwrap_or(usize::MAX);
        if rgba.len() != expected {
            return Err(DomainError::OverlayFrameWrongSize {
                expected,
                got: rgba.len(),
                width,
                height,
            });
        }
        Ok(Self {
            rgba,
            width,
            height,
        })
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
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
    fn accepts_correctly_sized_buffer() {
        let f = OverlayFrame::new(vec![0; 4 * 10 * 5], 10, 5).unwrap();
        assert_eq!(f.width(), 10);
        assert_eq!(f.height(), 5);
        assert_eq!(f.rgba().len(), 200);
    }

    #[test]
    fn rejects_zero_width() {
        let r = OverlayFrame::new(vec![], 0, 5);
        assert!(matches!(r, Err(DomainError::OverlayFrameZeroWidth)));
    }

    #[test]
    fn rejects_zero_height() {
        let r = OverlayFrame::new(vec![], 5, 0);
        assert!(matches!(r, Err(DomainError::OverlayFrameZeroHeight)));
    }

    #[test]
    fn rejects_mismatched_buffer_length() {
        let r = OverlayFrame::new(vec![0; 100], 10, 5);
        assert!(matches!(
            r,
            Err(DomainError::OverlayFrameWrongSize {
                expected: 200,
                got: 100,
                ..
            })
        ));
    }
}
