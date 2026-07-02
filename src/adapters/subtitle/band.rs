use image::{Rgba, RgbaImage};

pub const BAND_MAX_ALPHA: u8 = 235;
/// Fraction of the band over which the gradient ramps from transparent to
/// full darkness; below that point the band stays uniformly dark, matching
/// hajimari's bottom-up black gradient.
const RAMP_FRACTION: f32 = 0.6;

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Paint the darkening band from `band_top` to the bottom edge: transparent
/// at the top, easing to `BAND_MAX_ALPHA` black at 60% depth and holding it
/// to the bottom. Pixels above `band_top` are left untouched.
pub fn paint_gradient_band(img: &mut RgbaImage, band_top: u32) {
    let height = img.height();
    let width = img.width();
    if band_top >= height {
        return;
    }
    let span = (height - band_top) as f32;
    let ramp_rows = (span * RAMP_FRACTION).max(1.0);
    for y in band_top..height {
        let depth = (y - band_top) as f32;
        let alpha = (smoothstep(depth / ramp_rows) * f32::from(BAND_MAX_ALPHA)) as u8;
        for x in 0..width {
            img.put_pixel(x, y, Rgba([0, 0, 0, alpha]));
        }
    }
}
