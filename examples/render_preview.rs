//! Renders the subtitle band at several reveal stages for eyeballing:
//! `cargo run --example render_preview -- /tmp/kotoba_preview`

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use kotoba::adapters::subtitle::BandRenderer;
use kotoba::domain::language::LanguageCode;
use kotoba::domain::subtitle::{
    DialogueText, OriginalText, Subtitle, TranslatedLine, Translations,
};
use kotoba::domain::typewriter::RevealProgress;
use kotoba::ports::subtitle_renderer::SubtitleRenderer;

const SYSTEM_FONT: &str = "/System/Library/Fonts/Supplemental/Arial Unicode.ttf";

fn main() {
    let out_prefix = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "/tmp/kotoba_preview".to_owned());
    let renderer = BandRenderer::load(Path::new(SYSTEM_FONT)).expect("font");

    let subtitle = Subtitle::builder()
        .translations(Translations::single(TranslatedLine::new(LanguageCode::english(), DialogueText::new(
                "You should be aware that being that naive does not pay off in actual battle, Juna.",
            )
            .unwrap(),)))
        .original(
            OriginalText::new(
                "そのような甘えが、実戦では通用しないことをユウナさんも重々承知でしょう。",
            )
            .unwrap(),
        )
        .build();

    let full = subtitle.dialogue().as_str().chars().count();
    for (label, revealed) in [("start", 12), ("half", full / 2), ("full", full)] {
        let frame = renderer
            .render(1920, 378, &subtitle, RevealProgress::new(revealed), true)
            .expect("render");
        let img = image::RgbaImage::from_raw(frame.width(), frame.height(), frame.rgba().to_vec())
            .expect("image");
        let path = format!("{out_prefix}_{label}.png");
        img.save(&path).expect("save");
        println!("wrote {path}");
    }
}
