//! Deterministically render `tests/fixtures/japanese_text.png`.
//!
//! Run: `cargo run --release --example gen_japanese_fixture`.
//!
//! Uses `ab_glyph` + `image` + `imageproc` to rasterize a fixed string in
//! Arial Unicode (macOS-shipped, declared the project default at
//! `/System/Library/Fonts/Supplemental/Arial Unicode.ttf`). The output is
//! deterministic: same font file + same text + same canvas → identical bytes.
//!
//! On non-macOS, override the font with `KOTOBA_FIXTURE_FONT=/path/to/cjk.ttf`.

use std::env;
use std::path::PathBuf;

use ab_glyph::{FontVec, PxScale};
use image::{ImageFormat, Rgb, RgbImage};
use imageproc::drawing::draw_text_mut;

const DEFAULT_FONT: &str = "/System/Library/Fonts/Supplemental/Arial Unicode.ttf";
const TEXT: &str = "こんにちは、世界";
const WIDTH: u32 = 800;
const HEIGHT: u32 = 200;
const FONT_PX: f32 = 96.0;
const TEXT_COLOR: Rgb<u8> = Rgb([15, 15, 15]);
const BG_COLOR: Rgb<u8> = Rgb([245, 245, 245]);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let font_path = env::var("KOTOBA_FIXTURE_FONT").unwrap_or_else(|_| DEFAULT_FONT.to_owned());
    let font_bytes =
        std::fs::read(&font_path).map_err(|e| format!("read font {font_path}: {e}"))?;
    let font =
        FontVec::try_from_vec(font_bytes).map_err(|e| format!("parse font {font_path}: {e:?}"))?;

    let mut canvas: RgbImage = RgbImage::from_pixel(WIDTH, HEIGHT, BG_COLOR);
    let scale = PxScale::from(FONT_PX);

    let (text_w, text_h) = measure(&font, scale, TEXT);
    let x = ((WIDTH as f32 - text_w) / 2.0).round() as i32;
    let y = ((HEIGHT as f32 - text_h) / 2.0).round() as i32;

    draw_text_mut(&mut canvas, TEXT_COLOR, x, y, scale, &font, TEXT);

    let out_path = PathBuf::from("tests/fixtures/japanese_text.png");
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::File::create(&out_path)?;
    canvas.write_to(&mut file, ImageFormat::Png)?;
    println!(
        "wrote {} ({}x{}, {} bytes, text={TEXT:?})",
        out_path.display(),
        WIDTH,
        HEIGHT,
        std::fs::metadata(&out_path)?.len(),
    );
    Ok(())
}

fn measure(font: &FontVec, scale: PxScale, text: &str) -> (f32, f32) {
    use ab_glyph::{Font, ScaleFont};
    let scaled = font.as_scaled(scale);
    let mut width = 0.0_f32;
    let mut last = None;
    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(prev) = last {
            width += scaled.kern(prev, gid);
        }
        width += scaled.h_advance(gid);
        last = Some(gid);
    }
    let height = scaled.ascent() - scaled.descent();
    (width, height)
}
