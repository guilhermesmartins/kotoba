use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use image::{Rgba, RgbaImage};
use imageproc::drawing::draw_text_mut;

pub const TEXT_COLOR: Rgba<u8> = Rgba([255, 255, 255, 255]);
pub const ORIGINAL_COLOR: Rgba<u8> = Rgba([235, 235, 235, 255]);
pub const OUTLINE_COLOR: Rgba<u8> = Rgba([0, 0, 0, 255]);

pub fn line_metrics(font: &FontVec, scale: PxScale, line: &str) -> (f32, f32) {
    let scaled = font.as_scaled(scale);
    let mut width = 0.0_f32;
    let mut last_glyph_id = None;
    for ch in line.chars() {
        let glyph_id = scaled.glyph_id(ch);
        if let Some(prev) = last_glyph_id {
            width += scaled.kern(prev, glyph_id);
        }
        width += scaled.h_advance(glyph_id);
        last_glyph_id = Some(glyph_id);
    }
    let height = scaled.ascent() - scaled.descent();
    (width, height)
}

pub fn wrap(font: &FontVec, scale: PxScale, text: &str, max_width: f32) -> Vec<String> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<String> = Vec::new();
    for paragraph in text.split('\n') {
        wrap_paragraph(font, scale, paragraph, max_width, &mut lines);
    }
    lines
}

fn wrap_paragraph(
    font: &FontVec,
    scale: PxScale,
    paragraph: &str,
    max_width: f32,
    out: &mut Vec<String>,
) {
    if paragraph.trim().is_empty() {
        out.push(String::new());
        return;
    }
    let mut current = String::new();
    let space_w = line_metrics(font, scale, " ").0;
    for word in paragraph.split_whitespace() {
        let (w_width, _) = line_metrics(font, scale, word);
        if w_width > max_width {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            for chunk in char_wise_wrap(font, scale, word, max_width) {
                out.push(chunk);
            }
            continue;
        }
        let candidate_width = if current.is_empty() {
            w_width
        } else {
            line_metrics(font, scale, &current).0 + space_w + w_width
        };
        if candidate_width <= max_width {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(word);
        } else {
            out.push(std::mem::take(&mut current));
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
}

fn char_wise_wrap(font: &FontVec, scale: PxScale, word: &str, max_width: f32) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    for ch in word.chars() {
        let mut tentative = current.clone();
        tentative.push(ch);
        let (w, _) = line_metrics(font, scale, &tentative);
        if w > max_width && !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
            current.push(ch);
        } else {
            current = tentative;
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

pub fn fit(
    font: &FontVec,
    text: &str,
    max_width: f32,
    max_height: f32,
    min_px: f32,
    max_px: f32,
) -> (PxScale, Vec<String>, f32) {
    let mut size = max_px;
    while size >= min_px {
        let scale = PxScale::from(size);
        let lines = wrap(font, scale, text, max_width);
        if lines.is_empty() {
            return (scale, lines, 0.0);
        }
        let (_, line_h) = line_metrics(font, scale, "Hg");
        let total = line_h * lines.len() as f32;
        if total <= max_height {
            return (scale, lines, total);
        }
        size -= 1.0;
    }
    let scale = PxScale::from(min_px);
    let lines = wrap(font, scale, text, max_width);
    let (_, line_h) = line_metrics(font, scale, "Hg");
    let total = line_h * lines.len() as f32;
    (scale, lines, total)
}

// The heavy movie-subtitle outline hajimari fakes with ~9 stacked text
// shadows: a filled ring of radius 3 around the glyph.
const OUTLINE_OFFSETS: [(i32, i32); 28] = [
    (-3, 0),
    (3, 0),
    (0, -3),
    (0, 3),
    (-2, -2),
    (-2, 2),
    (2, -2),
    (2, 2),
    (-2, -1),
    (-2, 1),
    (2, -1),
    (2, 1),
    (-1, -2),
    (-1, 2),
    (1, -2),
    (1, 2),
    (-2, 0),
    (2, 0),
    (0, -2),
    (0, 2),
    (-1, -1),
    (-1, 1),
    (1, -1),
    (1, 1),
    (-1, 0),
    (1, 0),
    (0, -1),
    (0, 1),
];

pub fn draw_text_outlined(
    img: &mut RgbaImage,
    font: &FontVec,
    scale: PxScale,
    x: i32,
    y: i32,
    text: &str,
    color: Rgba<u8>,
) {
    for (dx, dy) in OUTLINE_OFFSETS {
        draw_text_mut(img, OUTLINE_COLOR, x + dx, y + dy, scale, font, text);
    }
    draw_text_mut(img, color, x, y, scale, font, text);
}

/// Draw wrapped lines, revealing at most `reveal_budget` characters across
/// the block (the typewriter effect). `None` reveals everything.
#[allow(clippy::too_many_arguments)]
pub fn draw_block_revealed(
    img: &mut RgbaImage,
    font: &FontVec,
    scale: PxScale,
    lines: &[String],
    x: i32,
    y_top: i32,
    color: Rgba<u8>,
    reveal_budget: Option<usize>,
) -> i32 {
    let (_, line_h) = line_metrics(font, scale, "Hg");
    let mut cursor_y = y_top as f32;
    let mut budget = reveal_budget;
    for line in lines {
        let visible: String = match &mut budget {
            None => line.clone(),
            Some(remaining) => {
                let take: String = line.chars().take(*remaining).collect();
                *remaining = remaining.saturating_sub(line.chars().count());
                take
            }
        };
        if !visible.is_empty() {
            draw_text_outlined(img, font, scale, x, cursor_y as i32, &visible, color);
        }
        cursor_y += line_h;
        if budget == Some(0) {
            break;
        }
    }
    cursor_y as i32
}
