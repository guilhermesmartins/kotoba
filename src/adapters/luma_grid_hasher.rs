use image::imageops::FilterType;

use crate::ports::perceptual_hasher::{HashError, PerceptualHash, PerceptualHasher};

const GRID_W: u32 = 64;
const GRID_H: u32 = 36;
/// Mean-luma delta a cell must move before it counts as changed. A cell a
/// glyph actually covers moves by 100+; a cell that only catches the resize
/// halo of a small ornament (blinking cursor, particle) moves by far less
/// and must not count, or the halo alone outnumbers the stability gate.
const CELL_DELTA: u8 = 25;

/// Downscales the frame to a fixed luma grid; distance counts the cells
/// whose brightness moved. A whole-frame perceptual hash (the previous
/// 8×8 mean hash) reads "white box on black screen" identically for every
/// dialogue line — the text occupies too little of the frame to flip any
/// bit — so line changes inside a game's dialogue box never triggered OCR.
/// At 64×36 a single text line spans dozens of cells and a line change
/// flips most of them, while a blinking advance-cursor touches a handful,
/// staying under the detector's stability threshold.
pub struct LumaGridHasher;

impl LumaGridHasher {
    pub fn new() -> Self {
        Self
    }
}

impl Default for LumaGridHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl PerceptualHasher for LumaGridHasher {
    fn hash(&self, png_bytes: &[u8]) -> Result<PerceptualHash, HashError> {
        let img = image::load_from_memory(png_bytes)
            .map_err(|e| HashError::Decode(format!("load image: {e}")))?;
        let grid = image::imageops::resize(&img.to_luma8(), GRID_W, GRID_H, FilterType::Triangle);
        Ok(PerceptualHash::from_bytes(grid.into_raw()))
    }

    fn distance(&self, a: &PerceptualHash, b: &PerceptualHash) -> Result<u32, HashError> {
        if a.as_bytes().len() != b.as_bytes().len() {
            return Err(HashError::LengthMismatch {
                a: a.as_bytes().len(),
                b: b.as_bytes().len(),
            });
        }
        let changed = a
            .as_bytes()
            .iter()
            .zip(b.as_bytes())
            .filter(|(cell_a, cell_b)| cell_a.abs_diff(**cell_b) > CELL_DELTA)
            .count();
        Ok(u32::try_from(changed).unwrap_or(u32::MAX))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};
    use std::io::Cursor;

    /// The stability threshold the change detector runs with; the tests
    /// assert against it so a real dialogue change clears the gate and
    /// cursor blinking stays under it.
    const STABILITY_DISTANCE: u32 = 5;

    fn png_of(f: impl Fn(u32, u32) -> Rgb<u8>) -> Vec<u8> {
        let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(1280, 720, f);
        let mut bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    const BLACK: Rgb<u8> = Rgb([0, 0, 0]);
    const WHITE: Rgb<u8> = Rgb([235, 235, 235]);
    const INK: Rgb<u8> = Rgb([40, 40, 40]);

    fn in_dialogue_box(x: u32, y: u32) -> bool {
        (210..940).contains(&x) && (500..640).contains(&y)
    }

    fn in_text_band(x: u32, y: u32) -> bool {
        (250..850).contains(&x) && (540..565).contains(&y)
    }

    /// The in-game frame: black screen, small white dialogue box, dark
    /// glyphs rendered as vertical stripes whose phase encodes "which line
    /// is on screen".
    fn game_frame(glyph_phase: u32) -> Vec<u8> {
        png_of(|x, y| {
            if !in_dialogue_box(x, y) {
                BLACK
            } else if in_text_band(x, y) && (x / 20).is_multiple_of(2) == (glyph_phase == 0) {
                INK
            } else {
                WHITE
            }
        })
    }

    #[test]
    fn identical_frames_have_zero_distance() {
        let h = LumaGridHasher::new();
        let a = h.hash(&game_frame(0)).unwrap();
        let b = h.hash(&game_frame(0)).unwrap();
        assert_eq!(h.distance(&a, &b).unwrap(), 0);
    }

    /// The bug this hasher exists to fix: a new dialogue line inside a small
    /// box on an otherwise static dark screen must register as a change,
    /// even though it barely moves the frame's overall brightness.
    #[test]
    fn dialogue_line_change_inside_small_box_clears_the_stability_gate() {
        let h = LumaGridHasher::new();
        let line_a = h.hash(&game_frame(0)).unwrap();
        let line_b = h.hash(&game_frame(1)).unwrap();
        let d = h.distance(&line_a, &line_b).unwrap();
        assert!(
            d > STABILITY_DISTANCE,
            "line change measured {d}, expected > {STABILITY_DISTANCE}"
        );
    }

    /// The blinking advance-cursor must NOT read as a change, or the
    /// detector fires every poll while the dialogue sits still.
    #[test]
    fn blinking_cursor_stays_under_the_stability_gate() {
        let h = LumaGridHasher::new();
        let cursor_off = h.hash(&game_frame(0)).unwrap();
        let with_cursor = png_of(|x, y| {
            if (900..925).contains(&x) && (600..625).contains(&y) {
                INK
            } else if !in_dialogue_box(x, y) {
                BLACK
            } else if in_text_band(x, y) && (x / 20).is_multiple_of(2) {
                INK
            } else {
                WHITE
            }
        });
        let cursor_on = h.hash(&with_cursor).unwrap();
        let d = h.distance(&cursor_off, &cursor_on).unwrap();
        assert!(
            d <= STABILITY_DISTANCE,
            "cursor blink measured {d}, expected <= {STABILITY_DISTANCE}"
        );
    }

    #[test]
    fn rejects_garbage_bytes() {
        let h = LumaGridHasher::new();
        assert!(matches!(h.hash(b"not-a-png"), Err(HashError::Decode(_))));
    }

    #[test]
    fn mismatched_grid_sizes_are_an_error() {
        let h = LumaGridHasher::new();
        let a = PerceptualHash::from_bytes(vec![0; 4]);
        let b = PerceptualHash::from_bytes(vec![0; 8]);
        assert!(matches!(
            h.distance(&a, &b),
            Err(HashError::LengthMismatch { a: 4, b: 8 })
        ));
    }
}
