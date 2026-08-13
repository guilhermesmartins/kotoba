use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;

use crate::domain::dialogue::DialogueTranslation;
use crate::domain::game_context::GameContext;
use crate::domain::language::LanguageCode;
use crate::domain::screenshot::Screenshot;
use crate::domain::subtitle::Subtitle;
use crate::domain::typewriter::TypewriterSpeed;
use crate::domain::translation_key::TranslationKey;
use crate::domain::usecase::reveal_subtitle::RevealEngine;
use crate::ports::dialogue_translator::{
    DialogueTranslator, PartialDialogue, PartialDialogueCallback, TranslateError,
};
use crate::ports::overlay_window::{OverlayError, OverlaySession};
use crate::ports::subtitle_renderer::{RenderError, SubtitleRenderer};
use crate::ports::translation_cache::TranslationCache;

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
    cache: Option<Arc<dyn TranslationCache>>,
}

impl TranslateDialogue {
    pub fn new(
        translator: Arc<dyn DialogueTranslator>,
        renderer: Arc<dyn SubtitleRenderer>,
    ) -> Self {
        Self {
            translator,
            renderer,
            cache: None,
        }
    }

    /// Reuse previous translations of the same line. The screenshot is the
    /// expensive half of a request, so a line the player has already seen —
    /// a re-read, a revisited scene — should not cost another one.
    pub fn with_cache(mut self, cache: Arc<dyn TranslationCache>) -> Self {
        self.cache = Some(cache);
        self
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
        // What the band is showing right now, so an identical re-translation
        // can leave it alone instead of retyping it.
        displayed: Option<Subtitle>,
        // What the on-device OCR read from this frame, if anything. Used only
        // as the cache key — the translator still sees the image.
        ocr_text: Option<&str>,
    ) -> Result<Option<Subtitle>, TranslateDialogueError> {
        tracing::info!(
            target: "kotoba::translate",
            lang = %langs.iter().map(LanguageCode::as_str).collect::<Vec<_>>().join(","),
            game = game.is_some(),
            "translating frame"
        );

        let cache_key = ocr_text.map(|text| TranslationKey::new(text, langs));
        if let (Some(key), Some(cache)) = (cache_key.as_ref(), self.cache.as_ref())
            && let Some(hit) = cache.get(key)
        {
            tracing::info!(
                target: "kotoba::translate",
                chars = hit.dialogue().as_str().chars().count(),
                "translation reused from cache; no API call"
            );
            self.reveal(&hit, view, session, langs, displayed).await?;
            return Ok(Some(hit));
        }

        let (tx, mut rx) = mpsc::unbounded_channel::<PartialDialogue>();
        let on_partial: PartialDialogueCallback = Arc::new(move |p: &PartialDialogue| {
            let _ = tx.send(p.clone());
        });

        let translate_fut =
            self.translator
                .translate_streaming(screenshot.png_bytes(), langs, game, on_partial);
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

        if let (Some(key), Some(cache)) = (cache_key.as_ref(), self.cache.as_ref()) {
            cache.put(key, subtitle.clone());
        }

        engine.absorb_final(&subtitle);
        while !engine.is_complete() {
            let now = ticker.tick().await;
            let elapsed = now.duration_since(last_tick);
            last_tick = now;
            Self::render_tick(&mut engine, elapsed, session).await?;
        }

        Ok(Some(subtitle))
    }

    /// Put an already-known subtitle on the band with the usual typewriter
    /// reveal. No translator, no network.
    async fn reveal(
        &self,
        subtitle: &Subtitle,
        view: RevealView,
        session: &mut OverlaySession,
        langs: &[LanguageCode],
        displayed: Option<Subtitle>,
    ) -> Result<(), TranslateDialogueError> {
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

        engine.absorb_final(subtitle);
        while !engine.is_complete() {
            let now = ticker.tick().await;
            let elapsed = now.duration_since(last_tick);
            last_tick = now;
            Self::render_tick(&mut engine, elapsed, session).await?;
        }
        Ok(())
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
