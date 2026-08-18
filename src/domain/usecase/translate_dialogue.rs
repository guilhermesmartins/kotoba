use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;

use crate::domain::dialogue::DialogueTranslation;
use crate::domain::game_context::GameContext;
use crate::domain::language::LanguageCode;
use crate::domain::screenshot::Screenshot;
use crate::domain::subtitle::Subtitle;
use crate::domain::typewriter::TypewriterSpeed;
use crate::domain::usecase::reveal_subtitle::RevealEngine;
use crate::ports::dialogue_translator::{
    DialogueTranslator, PartialDialogue, PartialDialogueCallback, TranslateError,
};
use crate::ports::overlay_window::{OverlayError, OverlaySession};
use crate::ports::subtitle_renderer::{RenderError, SubtitleRenderer};

#[derive(Debug, thiserror::Error)]
pub enum TranslateDialogueError {
    #[error("translate failed: {0}")]
    Translate(#[from] TranslateError),
    #[error("render failed: {0}")]
    Render(#[from] RenderError),
    #[error("overlay failed: {0}")]
    Overlay(#[from] OverlayError),
}

/// How the subtitle is revealed on screen for one detection.
#[derive(Debug, Clone, Copy)]
pub struct RevealView {
    pub viewport_w: u32,
    pub viewport_h: u32,
    pub speed: TypewriterSpeed,
    pub show_original: bool,
    /// Hide a visible subtitle when the model reports no dialogue in the
    /// frame — the line it was showing has left the screen.
    pub auto_hide: bool,
}

const MIN_TICK_MS: u64 = 10;

pub struct TranslateDialogue {
    translator: Arc<dyn DialogueTranslator>,
    renderer: Arc<dyn SubtitleRenderer>,
}

impl TranslateDialogue {
    pub fn new(
        translator: Arc<dyn DialogueTranslator>,
        renderer: Arc<dyn SubtitleRenderer>,
    ) -> Self {
        Self {
            translator,
            renderer,
        }
    }

    /// Translate the given frame and reveal the resulting subtitle on the
    /// overlay with the typewriter effect. Returns `Ok(None)` when the model
    /// finds no dialogue — the overlay is left exactly as it was.
    #[allow(clippy::too_many_arguments)]
    pub async fn run(
        &self,
        screenshot: &Screenshot,
        langs: &[LanguageCode],
        game: Option<&GameContext>,
        view: RevealView,
        session: &mut OverlaySession,
        // What the band is showing right now. It rides along to the model as
        // the prior line so the model itself can judge "same line, skip",
        // and lets an identical re-translation leave the band alone.
        displayed: Option<Subtitle>,
    ) -> Result<Option<Subtitle>, TranslateDialogueError> {
        tracing::info!(
            target: "kotoba::translate",
            lang = %langs.iter().map(LanguageCode::as_str).collect::<Vec<_>>().join(","),
            game = game.is_some(),
            prior = displayed.is_some(),
            "translating frame"
        );

        let (tx, mut rx) = mpsc::unbounded_channel::<PartialDialogue>();
        let on_partial: PartialDialogueCallback = Arc::new(move |p: &PartialDialogue| {
            let _ = tx.send(p.clone());
        });

        let prior = displayed.clone();
        let translate_fut = self.translator.translate_streaming(
            screenshot.png_bytes(),
            langs,
            game,
            prior.as_ref(),
            on_partial,
        );
        tokio::pin!(translate_fut);

        let mut engine = RevealEngine::new(
            Arc::clone(&self.renderer),
            view.viewport_w,
            view.viewport_h,
            view.speed,
            view.show_original,
            langs.first().cloned().unwrap_or_else(LanguageCode::english),
            displayed,
        );

        let tick_period = Duration::from_millis(view.speed.ms_per_char().max(MIN_TICK_MS));
        let mut ticker = tokio::time::interval(tick_period);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut last_tick = tokio::time::Instant::now();

        let translation = loop {
            tokio::select! {
                biased;
                result = &mut translate_fut => {
                    break result?;
                }
                Some(partial) = rx.recv() => {
                    engine.absorb_partial(&partial);
                }
                now = ticker.tick() => {
                    let elapsed = now.duration_since(last_tick);
                    last_tick = now;
                    Self::render_tick(&mut engine, elapsed, session).await?;
                }
            }
        };

        let subtitle = match translation {
            DialogueTranslation::NoDialogue {
                detected_source_lang,
            } => {
                if view.auto_hide && session.is_visible() {
                    session.hide().await?;
                    tracing::info!(
                        target: "kotoba::translate",
                        source = detected_source_lang.as_ref().map(LanguageCode::as_str),
                        "no dialogue on screen; subtitle hidden"
                    );
                } else {
                    tracing::info!(
                        target: "kotoba::translate",
                        source = detected_source_lang.as_ref().map(LanguageCode::as_str),
                        "no dialogue on screen; overlay untouched"
                    );
                }
                return Ok(None);
            }
            DialogueTranslation::SameAsLast => {
                tracing::info!(
                    target: "kotoba::translate",
                    "model says the line on the band is still on screen; overlay untouched"
                );
                return Ok(None);
            }
            DialogueTranslation::Dialogue {
                detected_source_lang,
                subtitle,
            } => {
                tracing::info!(
                    target: "kotoba::translate",
                    source = detected_source_lang.as_ref().map(LanguageCode::as_str),
                    chars = subtitle.dialogue().as_str().chars().count(),
                    "dialogue translated"
                );
                subtitle
            }
        };

        engine.absorb_final(&subtitle);
        while !engine.is_complete() {
            let now = ticker.tick().await;
            let elapsed = now.duration_since(last_tick);
            last_tick = now;
            Self::render_tick(&mut engine, elapsed, session).await?;
        }

        Ok(Some(subtitle))
    }

    async fn render_tick(
        engine: &mut RevealEngine,
        elapsed: Duration,
        session: &mut OverlaySession,
    ) -> Result<(), TranslateDialogueError> {
        if let Some(frame) = engine.tick(elapsed)? {
            session.show_or_update(frame).await?;
        }
        Ok(())
    }
}
