#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use kotoba::adapters::subtitle::BandRenderer;
use kotoba::domain::language::LanguageCode;
use kotoba::domain::subtitle::{
    DialogueText, OriginalText, SpeakerName, Subtitle, TranslatedLine, Translations,
};
use kotoba::domain::typewriter::RevealProgress;
use kotoba::ports::subtitle_renderer::SubtitleRenderer;

const SYSTEM_FONT: &str = "/System/Library/Fonts/Supplemental/Arial Unicode.ttf";
const VW: u32 = 1920;
const VH: u32 = 378;

fn load_renderer() -> Option<BandRenderer> {
    let p = Path::new(SYSTEM_FONT);
    if !p.exists() {
        eprintln!("skipping: system font not available at {SYSTEM_FONT}");
        return None;
    }
    BandRenderer::load(p).ok()
}

fn subtitle_full() -> Subtitle {
    Subtitle::builder()
        .translations(Translations::single(
            TranslatedLine::new(
                LanguageCode::english(),
                DialogueText::new("You should be aware that being that naive does not pay off.")
                    .unwrap(),
            )
            .with_speaker(Some(SpeakerName::new("Claire").unwrap())),
        ))
        .original(OriginalText::new("そのような甘えが、実戦では通用しないことを").unwrap())
        .build()
}

/// The same line with the speaker named in two languages — the band should
/// show "Claire (Клэр)".
fn subtitle_two_language_speaker() -> Subtitle {
    let en = TranslatedLine::new(
        LanguageCode::english(),
        DialogueText::new("You should be aware.").unwrap(),
    )
    .with_speaker(Some(SpeakerName::new("Claire").unwrap()));
    let ru = TranslatedLine::new(
        LanguageCode::new("ru").unwrap(),
        DialogueText::new("Тебе стоит понимать.").unwrap(),
    )
    .with_speaker(Some(SpeakerName::new("Клэр").unwrap()));
    Subtitle::builder()
        .translations(Translations::new(vec![en, ru]).unwrap())
        .build()
}

fn full_reveal(subtitle: &Subtitle) -> RevealProgress {
    RevealProgress::new(subtitle.dialogue().as_str().chars().count())
}

/// Sum alpha over the rightmost 100 pixels of a row — the text is
/// left-aligned, so this samples the pure gradient.
fn row_alpha_sum(rgba: &[u8], row: u32) -> u64 {
    let row_size = (VW as usize) * 4;
    let start = (row as usize) * row_size + ((VW as usize) - 100) * 4;
    let end = (row as usize + 1) * row_size;
    rgba[start..end]
        .chunks_exact(4)
        .map(|px| u64::from(px[3]))
        .sum()
}

fn text_pixel_count(rgba: &[u8]) -> usize {
    // White-ish pixels: the dialogue/speaker fill color.
    rgba.chunks_exact(4)
        .filter(|px| px[0] > 200 && px[1] > 200 && px[2] > 200 && px[3] > 200)
        .count()
}

#[test]
fn the_alternate_speaker_name_is_drawn_beside_the_lead_one() {
    let Some(renderer) = load_renderer() else {
        return;
    };
    // Same lead name, same lead text — the only difference is the second
    // language's rendering of the speaker, so any extra ink is that aside.
    let two = subtitle_two_language_speaker();
    let one = Subtitle::builder()
        .translations(Translations::single(
            TranslatedLine::new(
                LanguageCode::english(),
                DialogueText::new("You should be aware.").unwrap(),
            )
            .with_speaker(Some(SpeakerName::new("Claire").unwrap())),
        ))
        .build();

    let with_alt = renderer
        .render(VW, VH, &two, full_reveal(&two), false)
        .unwrap();
    let without_alt = renderer
        .render(VW, VH, &one, full_reveal(&one), false)
        .unwrap();

    assert!(
        text_pixel_count(with_alt.rgba()) > text_pixel_count(without_alt.rgba()),
        "the second language's speaker name was never drawn"
    );
}

#[test]
fn band_gradient_darkens_top_to_bottom_and_is_transparent_above() {
    let Some(renderer) = load_renderer() else {
        return;
    };
    let subtitle = subtitle_full();
    let frame = renderer
        .render(VW, VH, &subtitle, full_reveal(&subtitle), true)
        .unwrap();
    let rgba = frame.rgba();

    assert_eq!(row_alpha_sum(rgba, 0), 0, "top row must be transparent");

    let bottom = row_alpha_sum(rgba, VH - 1);
    let upper_band = row_alpha_sum(rgba, VH - 40);
    assert!(bottom > 0, "bottom row must be darkened");
    assert!(
        bottom >= upper_band,
        "gradient must not lighten toward the bottom"
    );

    // Find the band top: first row with any alpha. Rows above it must be 0.
    let band_top = (0..VH)
        .find(|&row| row_alpha_sum(rgba, row) > 0)
        .expect("band exists");
    assert!(band_top > 0, "band must not cover the whole viewport");
    let mid_band = band_top + (VH - band_top) / 2;
    assert!(
        row_alpha_sum(rgba, mid_band) > row_alpha_sum(rgba, band_top),
        "alpha must increase with depth into the band"
    );
}

#[test]
fn typewriter_reveal_draws_fewer_text_pixels_than_full() {
    let Some(renderer) = load_renderer() else {
        return;
    };
    let subtitle = subtitle_full();

    let partial = renderer
        .render(VW, VH, &subtitle, RevealProgress::new(5), true)
        .unwrap();
    let full = renderer
        .render(VW, VH, &subtitle, full_reveal(&subtitle), true)
        .unwrap();
    let zero = renderer
        .render(VW, VH, &subtitle, RevealProgress::new(0), true)
        .unwrap();

    let partial_px = text_pixel_count(partial.rgba());
    let full_px = text_pixel_count(full.rgba());
    let zero_px = text_pixel_count(zero.rgba());

    assert!(
        zero_px < partial_px,
        "5 revealed chars must draw more than 0 ({zero_px} vs {partial_px})"
    );
    assert!(
        partial_px < full_px,
        "partial reveal must draw fewer text pixels than full ({partial_px} vs {full_px})"
    );
}

#[test]
fn speaker_renders_above_the_dialogue_line() {
    let Some(renderer) = load_renderer() else {
        return;
    };
    let with_speaker = subtitle_full();
    let without_speaker = Subtitle::builder()
        .translations(Translations::single(TranslatedLine::new(LanguageCode::english(), DialogueText::new(with_speaker.dialogue().as_str()).unwrap())))
        .original(OriginalText::new("そのような甘えが、実戦では通用しないことを").unwrap())
        .build();

    let frame_with = renderer
        .render(VW, VH, &with_speaker, full_reveal(&with_speaker), true)
        .unwrap();
    let frame_without = renderer
        .render(VW, VH, &without_speaker, full_reveal(&without_speaker), true)
        .unwrap();

    let first_text_row = |rgba: &[u8]| -> u32 {
        (0..VH)
            .find(|&row| {
                let row_size = (VW as usize) * 4;
                let start = (row as usize) * row_size;
                rgba[start..start + row_size]
                    .chunks_exact(4)
                    .any(|px| px[0] > 200 && px[1] > 200 && px[2] > 200 && px[3] > 200)
            })
            .expect("some text drawn")
    };

    assert!(
        first_text_row(frame_with.rgba()) < first_text_row(frame_without.rgba()),
        "the speaker block must start above where the dialogue alone starts"
    );
}

#[test]
fn original_line_can_be_hidden() {
    let Some(renderer) = load_renderer() else {
        return;
    };
    let subtitle = subtitle_full();
    let shown = renderer
        .render(VW, VH, &subtitle, full_reveal(&subtitle), true)
        .unwrap();
    let hidden = renderer
        .render(VW, VH, &subtitle, full_reveal(&subtitle), false)
        .unwrap();
    assert!(
        text_pixel_count(shown.rgba()) > text_pixel_count(hidden.rgba()),
        "hiding the original line must reduce drawn text"
    );
}

#[test]
fn band_grows_with_longer_dialogue_but_never_exceeds_viewport() {
    let Some(renderer) = load_renderer() else {
        return;
    };
    let short = Subtitle::builder()
        .translations(Translations::single(TranslatedLine::new(LanguageCode::english(), DialogueText::new("Hi.").unwrap())))
        .build();
    let long = Subtitle::builder()
        .translations(Translations::single(TranslatedLine::new(LanguageCode::english(), DialogueText::new(
                "This is a much longer dialogue line that will certainly wrap over \
                 several rendered lines in the subtitle band, growing the darkened \
                 area toward the top of the band window while staying clamped.",
            )
            .unwrap(),)))
        .build();

    let band_top_of = |subtitle: &Subtitle| -> u32 {
        let frame = renderer
            .render(VW, VH, subtitle, full_reveal(subtitle), true)
            .unwrap();
        let rgba = frame.rgba();
        (0..VH)
            .find(|&row| row_alpha_sum(rgba, row) > 0)
            .expect("band exists")
    };

    let short_top = band_top_of(&short);
    let long_top = band_top_of(&long);
    assert!(
        long_top < short_top,
        "longer dialogue must grow the band upward ({long_top} vs {short_top})"
    );
    // Clamp: the short band is at least 16% of the viewport.
    assert!(
        short_top <= VH - (VH as f32 * 0.16) as u32,
        "band must never be shorter than the minimum"
    );
}
