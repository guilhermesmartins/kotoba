use std::path::Path;

use ab_glyph::{FontVec, PxScale};
use image::{Rgba, RgbaImage};

use crate::adapters::subtitle::band::paint_gradient_band;
use crate::adapters::subtitle::layout::{
    ORIGINAL_COLOR, TEXT_COLOR, draw_block_revealed, draw_text_outlined, fit, line_metrics, wrap,
};
use crate::domain::overlay_frame::OverlayFrame;
use crate::domain::subtitle::Subtitle;
use crate::domain::typewriter::RevealProgress;
use crate::ports::subtitle_renderer::{RenderError, SubtitleRenderer};

const MARGIN_X_RATIO: f32 = 0.06;
const WRAP_WIDTH_RATIO: f32 = 0.88;
const DIALOGUE_MAX_PX: f32 = 46.0;
const DIALOGUE_MIN_PX: f32 = 22.0;
const DIALOGUE_MAX_HEIGHT_RATIO: f32 = 0.5;
const SPEAKER_SCALE: f32 = 1.35;
const ORIGINAL_SCALE: f32 = 0.7;
const BLOCK_GAP: f32 = 8.0;
const TOP_PAD_RATIO: f32 = 0.04;
const BOTTOM_PAD_RATIO: f32 = 0.05;
const MIN_BAND_RATIO: f32 = 0.16;

pub struct BandRenderer {
    font: FontVec,
}

impl BandRenderer {
    pub fn load(font_path: &Path) -> Result<Self, RenderError> {
        let bytes = std::fs::read(font_path)
            .map_err(|e| RenderError::FontLoad(format!("read {}: {e}", font_path.display())))?;
        Self::from_bytes(bytes)
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, RenderError> {
        let font = FontVec::try_from_vec(bytes)
            .map_err(|e| RenderError::FontLoad(format!("parse font: {e:?}")))?;
        Ok(Self { font })
    }
}

impl SubtitleRenderer for BandRenderer {
    fn render(
        &self,
        viewport_w: u32,
        viewport_h: u32,
        subtitle: &Subtitle,
        revealed: RevealProgress,
        show_original: bool,
    ) -> Result<OverlayFrame, RenderError> {
        let mut canvas = RgbaImage::from_pixel(viewport_w, viewport_h, Rgba([0, 0, 0, 0]));

        let vw = viewport_w as f32;
        let vh = viewport_h as f32;
        let margin_x = (vw * MARGIN_X_RATIO) as i32;
        let wrap_width = vw * WRAP_WIDTH_RATIO;

        let (dialogue_scale, dialogue_lines, dialogue_h) = fit(
            &self.font,
            subtitle.dialogue().as_str(),
            wrap_width,
            vh * DIALOGUE_MAX_HEIGHT_RATIO,
            DIALOGUE_MIN_PX,
            DIALOGUE_MAX_PX,
        );

        let speaker_scale = PxScale::from(dialogue_scale.y * SPEAKER_SCALE);
        let speaker_h = subtitle
            .speaker()
            .map(|s| line_metrics(&self.font, speaker_scale, s.as_str()).1)
            .unwrap_or(0.0);

        let original_scale = PxScale::from(dialogue_scale.y * ORIGINAL_SCALE);
        let original_lines = match subtitle.original() {
            Some(original) if show_original => {
                wrap(&self.font, original_scale, original.as_str(), wrap_width)
            }
            Some(_) | None => Vec::new(),
        };
        let original_h = if original_lines.is_empty() {
            0.0
        } else {
            let (_, line_h) = line_metrics(&self.font, original_scale, "Hg");
            line_h * original_lines.len() as f32
        };

        let mut content_h = dialogue_h;
        if speaker_h > 0.0 {
            content_h += speaker_h + BLOCK_GAP;
        }
        if original_h > 0.0 {
            content_h += original_h + BLOCK_GAP;
        }

        let top_pad = vh * TOP_PAD_RATIO;
        let bottom_pad = vh * BOTTOM_PAD_RATIO;
        let band_h = (content_h + top_pad + bottom_pad).clamp(vh * MIN_BAND_RATIO, vh);
        let band_top = (vh - band_h).max(0.0) as u32;

        paint_gradient_band(&mut canvas, band_top);

        let mut cursor_y = (vh - bottom_pad - content_h) as i32;
        if let Some(speaker) = subtitle.speaker() {
            // Faux bold: the speaker name draws twice, one pixel apart.
            draw_text_outlined(
                &mut canvas,
                &self.font,
                speaker_scale,
                margin_x,
                cursor_y,
                speaker.as_str(),
                TEXT_COLOR,
            );
            draw_text_outlined(
                &mut canvas,
                &self.font,
                speaker_scale,
                margin_x + 1,
                cursor_y,
                speaker.as_str(),
                TEXT_COLOR,
            );
            cursor_y += (speaker_h + BLOCK_GAP) as i32;
        }

        cursor_y = draw_block_revealed(
            &mut canvas,
            &self.font,
            dialogue_scale,
            &dialogue_lines,
            margin_x,
            cursor_y,
            TEXT_COLOR,
            Some(revealed.get()),
        );

        if !original_lines.is_empty() {
            draw_block_revealed(
                &mut canvas,
                &self.font,
                original_scale,
                &original_lines,
                margin_x,
                cursor_y + BLOCK_GAP as i32,
                ORIGINAL_COLOR,
                None,
            );
        }

        let raw = canvas.into_raw();
        OverlayFrame::new(raw, viewport_w, viewport_h)
            .map_err(|e| RenderError::Internal(format!("overlay frame: {e}")))
    }
}
