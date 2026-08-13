#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod fakes;

use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cucumber::{World, gherkin::Step, given, then, when};

use kotoba::adapters::api_key::{KeySource, ResolveKeyError, resolve_api_key};
use kotoba::adapters::llm::{OpenAiCompatible, build as build_translator, glossary_preamble};
use kotoba::adapters::settings_ui::draft::{DraftField, DraftSettings};
use kotoba::adapters::translation_cache_lru::LruTranslationCache;
use kotoba::domain::dialogue::DialogueTranslation;
use kotoba::domain::game_context::{GameContext, ProcessName, WindowTitle};
use kotoba::domain::glossary::{Glossary, GlossaryEntry};
use kotoba::domain::hotkey::HotkeyCombo;
use kotoba::domain::language::{LanguageCode, TargetLanguages};
use kotoba::domain::provider::{ApiKey, BaseUrl, ProviderConfig, ProviderKind, SecretRef};
use kotoba::domain::settings::ModelName;
use kotoba::domain::screenshot::Screenshot;
use kotoba::domain::settings::Settings;
use kotoba::domain::subtitle::{
    DialogueText, OriginalText, SpeakerName, Subtitle, TranslatedLine, Translations,
};
use kotoba::domain::typewriter::{Typewriter, TypewriterSpeed};
use kotoba::domain::anki::{AnkiCard, CardDirection, DeckName};
use kotoba::domain::transcript::{LineVerdict, TranscriptEntry};
use kotoba::domain::usecase::build_anki_cards::build_anki_cards;
use kotoba::domain::usecase::cycle_speed::{CycleSpeed, CycleSpeedError};
use kotoba::domain::usecase::dismiss::Dismiss;
use kotoba::domain::usecase::export_anki::{CardAudio, ExportAnki, ExportAnkiError, ExportReport};
use kotoba::domain::usecase::record_transcript::RecordTranscript;
use kotoba::domain::usecase::revise_transcript::ReviseTranscript;
use kotoba::domain::usecase::translate_dialogue::{
    RevealView, TranslateDialogue, TranslateDialogueError,
};
use kotoba::domain::usecase::watch::{Watch, WatchConfig, WatchError, WatchOutcome, WatchState, WatchSwitch};
use kotoba::ports::change_detector::ChangeDetector;
use kotoba::ports::dialogue_translator::{DialogueTranslator, PartialDialogue, TranslateError};
use kotoba::ports::on_device_ocr::OnDeviceOcr;
use kotoba::ports::overlay_window::OverlaySession;
use kotoba::ports::game_context_probe::GameContextProbe;
use kotoba::ports::screen_capture::{CaptureError, ScreenCapture};
use kotoba::ports::secret_store::SecretStore;
use kotoba::ports::settings_store::SettingsStore;
use kotoba::ports::subtitle_renderer::SubtitleRenderer;
use kotoba::ports::translation_cache::TranslationCache;

use kotoba::ports::card_exporter::CardExporter;
use kotoba::ports::dialogue_judge::DialogueJudge;
use kotoba::ports::speech_synthesizer::SpeechSynthesizer;
use kotoba::ports::transcript_store::TranscriptStore;

use fakes::capture_fake::FakeScreenCapture;
use fakes::card_exporter_fake::FakeCardExporter;
use fakes::change_detector_fake::FakeChangeDetector;
use fakes::game_probe_fake::FakeGameContextProbe;
use fakes::judge_fake::FakeDialogueJudge;
use fakes::ocr_fake::FakeOcr;
use fakes::secret_store_fake::FakeSecretStore;
use fakes::overlay_fake::{OverlayCallLog, OverlayDelays, new_handle};
use fakes::renderer_fake::FakeSubtitleRenderer;
use fakes::settings_fake::InMemorySettingsStore;
use fakes::speech_fake::{FakeSpeechSynthesizer, fake_voice_bytes};
use fakes::transcript_store_fake::FakeTranscriptStore;
use fakes::translator_fake::FakeDialogueTranslator;

const TEST_VIEWPORT_W: u32 = 1920;
const TEST_VIEWPORT_H: u32 = 378;

#[derive(Debug, World)]
#[world(init = Self::initial)]
pub struct KotobaWorld {
    typewriter: Option<Typewriter>,
    reveal_speed: Option<TypewriterSpeed>,
    capture: Arc<FakeScreenCapture>,
    ocr: Arc<FakeOcr>,
    change_detector: Arc<FakeChangeDetector>,
    translator: Arc<FakeDialogueTranslator>,
    renderer: Arc<FakeSubtitleRenderer>,
    overlay_log: Arc<Mutex<OverlayCallLog>>,
    overlay_delays: Arc<OverlayDelays>,
    session: OverlaySession,
    settings_store: Arc<InMemorySettingsStore>,
    watch_config: WatchConfig,
    watch_state: WatchState,
    watch_switch: Option<WatchSwitch>,
    last_watch: Option<Result<WatchOutcome, WatchError>>,
    target_langs: TargetLanguages,
    last_translate: Option<Result<Option<Subtitle>, TranslateDialogueError>>,
    last_cycle_speed: Option<Result<TypewriterSpeed, CycleSpeedError>>,
    secret_store: Arc<FakeSecretStore>,
    game_probe: Arc<FakeGameContextProbe>,
    provider_config: Option<ProviderConfig>,
    built_translator: Option<Arc<OpenAiCompatible>>,
    env_key: Option<String>,
    last_resolve: Option<Result<(ApiKey, KeySource), ResolveKeyError>>,
    glossary: Option<Glossary>,
    draft: Option<DraftSettings>,
    auto_hide: bool,
    translation_cache: Arc<LruTranslationCache>,
    /// What the OCR gate read for the frame being translated — the cache key.
    ocr_text: Option<String>,
    transcript_store: Arc<FakeTranscriptStore>,
    transcript_recorder: Option<RecordTranscript>,
    transcript_source: Option<LanguageCode>,
    speech: Arc<FakeSpeechSynthesizer>,
    card_exporter: Arc<FakeCardExporter>,
    built_cards: Vec<AnkiCard>,
    last_export: Option<Result<ExportReport, ExportAnkiError>>,
    judge: Arc<FakeDialogueJudge>,
    /// Verdicts aligned with the transcript entries they were judged from.
    last_revision: Vec<(TranscriptEntry, LineVerdict)>,
}

impl KotobaWorld {
    fn initial() -> Self {
        let (hidden, overlay_log, overlay_delays) = new_handle();
        Self {
            typewriter: None,
            reveal_speed: None,
            capture: Arc::new(FakeScreenCapture::new()),
            ocr: Arc::new(FakeOcr::new()),
            change_detector: Arc::new(FakeChangeDetector::new()),
            translator: Arc::new(FakeDialogueTranslator::new()),
            renderer: Arc::new(FakeSubtitleRenderer::new()),
            overlay_log,
            overlay_delays,
            session: OverlaySession::new(hidden),
            settings_store: Arc::new(InMemorySettingsStore::empty()),
            watch_config: WatchConfig::default(),
            watch_state: WatchState::new(),
            watch_switch: None,
            last_watch: None,
            target_langs: TargetLanguages::parse("en").expect("default language"),
            last_translate: None,
            last_cycle_speed: None,
            secret_store: Arc::new(FakeSecretStore::new()),
            game_probe: Arc::new(FakeGameContextProbe::new()),
            provider_config: None,
            built_translator: None,
            env_key: None,
            last_resolve: None,
            glossary: None,
            draft: None,
            auto_hide: true,
            translation_cache: Arc::new(LruTranslationCache::new(
                NonZeroUsize::new(64).expect("non-zero"),
            )),
            ocr_text: None,
            transcript_store: Arc::new(FakeTranscriptStore::new()),
            transcript_recorder: None,
            transcript_source: None,
            speech: Arc::new(FakeSpeechSynthesizer::new()),
            card_exporter: Arc::new(FakeCardExporter::new()),
            built_cards: Vec::new(),
            last_export: None,
            judge: Arc::new(FakeDialogueJudge::new()),
            last_revision: Vec::new(),
        }
    }

    fn default_settings() -> Settings {
        Settings::builder()
            .translate_hotkey(HotkeyCombo::parse("Cmd+Shift+T").unwrap())
            .toggle_watch_hotkey(HotkeyCombo::parse("Cmd+Shift+W").unwrap())
            .dismiss_hotkey(HotkeyCombo::parse("Cmd+Shift+D").unwrap())
            .cycle_speed_hotkey(HotkeyCombo::parse("Cmd+Shift+S").unwrap())
            .target_language(LanguageCode::english())
            .provider(ProviderConfig::default_for(ProviderKind::OpenAi))
            .build()
    }

    fn last_subtitle(&self) -> &Subtitle {
        match &self.last_translate {
            Some(Ok(Some(subtitle))) => subtitle,
            other => panic!("expected a revealed subtitle, got {other:?}"),
        }
    }
}

fn parse_speed(raw: &str) -> TypewriterSpeed {
    match raw {
        "Slow" => TypewriterSpeed::Slow,
        "Normal" => TypewriterSpeed::Normal,
        "Fast" => TypewriterSpeed::Fast,
        "Immediate" => TypewriterSpeed::Immediate,
        other => panic!("unknown speed {other:?}"),
    }
}

fn typewriter(world: &mut KotobaWorld) -> &mut Typewriter {
    world.typewriter.as_mut().expect("no typewriter started")
}

// --- Typewriter (pure domain) ---

#[given(expr = "a typewriter at {word} speed")]
fn a_typewriter_at_speed(world: &mut KotobaWorld, speed: String) {
    world.typewriter = Some(Typewriter::start(parse_speed(&speed)));
}

#[given(expr = "the full translation {string} has arrived")]
fn full_translation_arrived(world: &mut KotobaWorld, text: String) {
    let t = typewriter(world);
    t.feed(&text);
    t.finalize();
}

#[given(expr = "the partial translation {string} has streamed in")]
#[when(expr = "the partial translation {string} has streamed in")]
fn partial_translation_streamed(world: &mut KotobaWorld, text: String) {
    typewriter(world).feed(&text);
}

#[when(expr = "{int} milliseconds elapse")]
fn milliseconds_elapse(world: &mut KotobaWorld, ms: u64) {
    typewriter(world).advance(Duration::from_millis(ms));
}

#[when("the stream is finalized")]
fn stream_finalized(world: &mut KotobaWorld) {
    typewriter(world).finalize();
}

#[when(expr = "the dialogue is replaced with {string}")]
fn dialogue_replaced(world: &mut KotobaWorld, text: String) {
    typewriter(world).replace(&text);
}

#[then(expr = "exactly {int} characters are revealed")]
fn exactly_n_revealed(world: &mut KotobaWorld, n: usize) {
    assert_eq!(typewriter(world).progress().get(), n);
}

#[then("the reveal is complete")]
fn reveal_is_complete(world: &mut KotobaWorld) {
    assert!(typewriter(world).is_complete());
}

#[then("the reveal is not complete")]
fn reveal_is_not_complete(world: &mut KotobaWorld) {
    assert!(!typewriter(world).is_complete());
}

// --- Reveal speed ---

#[given(expr = "the reveal speed is {word}")]
fn reveal_speed_is(world: &mut KotobaWorld, speed: String) {
    world.reveal_speed = Some(parse_speed(&speed));
}

#[when("the reveal speed is cycled")]
fn reveal_speed_cycled(world: &mut KotobaWorld) {
    let current = world.reveal_speed.expect("no reveal speed set");
    world.reveal_speed = Some(current.cycled());
}

#[then(expr = "the reveal speed is {word}")]
fn reveal_speed_should_be(world: &mut KotobaWorld, speed: String) {
    assert_eq!(world.reveal_speed, Some(parse_speed(&speed)));
}

#[then(expr = "the per-character delay is {int} milliseconds")]
fn per_char_delay_is(world: &mut KotobaWorld, ms: u64) {
    let speed = world.reveal_speed.expect("no reveal speed set");
    assert_eq!(speed.ms_per_char(), ms);
}

#[when("the cycle speed use case runs")]
async fn cycle_speed_use_case_runs(world: &mut KotobaWorld) {
    let use_case = CycleSpeed::new(Arc::clone(&world.settings_store) as Arc<dyn SettingsStore>);
    world.last_cycle_speed = Some(use_case.run().await);
}

#[then(expr = "the persisted reveal speed is {word}")]
fn persisted_reveal_speed_is(world: &mut KotobaWorld, speed: String) {
    let persisted = world
        .settings_store
        .snapshot()
        .expect("no settings persisted");
    assert_eq!(persisted.reveal_speed(), parse_speed(&speed));
}

// --- Watch pipeline ---

#[given(expr = "a watch pipeline with edit distance threshold {int}")]
fn a_watch_pipeline(world: &mut KotobaWorld, threshold: usize) {
    world.watch_config = WatchConfig {
        edit_distance_threshold: threshold,
        ..WatchConfig::default()
    };
    world.watch_state = WatchState::new();
    world.capture.returns_ok(vec![9, 9, 9, 9], 1920, 1080);
}

#[given(expr = "the OCR gate read {string} from the frame")]
fn ocr_gate_read(world: &mut KotobaWorld, text: String) {
    world.ocr_text = Some(text);
}

#[then(expr = "the translator was called exactly {int} time")]
fn translator_call_count_is(world: &mut KotobaWorld, expected: usize) {
    assert_eq!(
        world.translator.call_count(),
        expected,
        "an API call was spent that the cache should have covered"
    );
}

#[given(expr = "the text must hold still for {int} ms, polling every {int} ms")]
fn watch_settle_delay(world: &mut KotobaWorld, settle_ms: u64, interval_ms: u64) {
    world.watch_config = world
        .watch_config
        .with_settle_delay(settle_ms, interval_ms);
    world.watch_state = WatchState::new();
}

#[given(expr = "the overlay hides {int} ms after the text goes, polling every {int} ms")]
fn watch_hide_delay(world: &mut KotobaWorld, hide_delay_ms: u64, interval_ms: u64) {
    world.watch_config = world.watch_config.with_hide_delay(hide_delay_ms, interval_ms);
    world.watch_state = WatchState::new();
}

#[given("the change detector reports a change")]
fn change_detector_reports_change(world: &mut KotobaWorld) {
    world.change_detector.enqueue_changed();
}

#[given("the change detector reports no change")]
fn change_detector_reports_no_change(world: &mut KotobaWorld) {
    world.change_detector.enqueue_no_change();
}

#[given(expr = "the on-device OCR reads {string}")]
fn ocr_reads(world: &mut KotobaWorld, text: String) {
    world.ocr.enqueue_text(&text);
}

#[given("the screen capture fails with permission denied")]
fn capture_fails_permission(world: &mut KotobaWorld) {
    world.capture.returns_err(CaptureError::PermissionDenied);
}

#[when("the watcher ticks")]
async fn watcher_ticks(world: &mut KotobaWorld) {
    let watch = Watch::new(
        Arc::clone(&world.capture) as Arc<dyn ScreenCapture>,
        Arc::clone(&world.ocr) as Arc<dyn OnDeviceOcr>,
        Arc::clone(&world.change_detector) as Arc<dyn ChangeDetector>,
        world.watch_config,
    );
    world.last_watch = Some(watch.tick(&mut world.watch_state).await);
}

#[then("the watch outcome is no change")]
fn watch_outcome_no_change(world: &mut KotobaWorld) {
    assert!(matches!(
        world.last_watch,
        Some(Ok(WatchOutcome::NoChange))
    ));
}

#[then("the watch outcome is unchanged text")]
fn watch_outcome_unchanged(world: &mut KotobaWorld) {
    assert!(matches!(
        world.last_watch,
        Some(Ok(WatchOutcome::Unchanged))
    ));
}

#[then(expr = "the watch outcome is new text {string}")]
fn watch_outcome_new_text(world: &mut KotobaWorld, expected: String) {
    match &world.last_watch {
        Some(Ok(WatchOutcome::NewText { text, screenshot: _ })) => assert_eq!(text, &expected),
        other => panic!("expected NewText, got {other:?}"),
    }
}

#[then("the watch outcome carries the captured screenshot")]
fn watch_outcome_carries_screenshot(world: &mut KotobaWorld) {
    match &world.last_watch {
        Some(Ok(WatchOutcome::NewText { text: _, screenshot })) => {
            assert!(!screenshot.png_bytes().is_empty());
            assert_eq!(screenshot.width(), 1920);
            assert_eq!(screenshot.height(), 1080);
        }
        other => panic!("expected NewText with screenshot, got {other:?}"),
    }
}

#[then("the watch outcome is text vanished")]
fn watch_outcome_text_vanished(world: &mut KotobaWorld) {
    assert!(matches!(
        world.last_watch,
        Some(Ok(WatchOutcome::TextVanished))
    ));
}

#[given("auto-hide is disabled")]
fn auto_hide_disabled(world: &mut KotobaWorld) {
    world.auto_hide = false;
}

// Mirrors the worker's handling of a Vanished watch signal.
#[when("the vanished signal is handled")]
async fn vanished_signal_handled(world: &mut KotobaWorld) {
    if world.auto_hide {
        world.session.hide().await.expect("hide failed");
    }
}

#[then("the overlay was never shown")]
fn overlay_never_shown(world: &mut KotobaWorld) {
    let log = world.overlay_log.lock().unwrap();
    assert!(log.shows.is_empty());
    assert!(log.updates.is_empty());
}

#[then("the watch tick fails with a capture error")]
fn watch_tick_fails_capture(world: &mut KotobaWorld) {
    assert!(matches!(
        world.last_watch,
        Some(Err(WatchError::Capture(_)))
    ));
}

#[then("the screen was never captured")]
fn screen_never_captured(world: &mut KotobaWorld) {
    assert_eq!(world.capture.call_count(), 0);
}

#[then("the screen was captured exactly once")]
fn screen_captured_once(world: &mut KotobaWorld) {
    assert_eq!(world.capture.call_count(), 1);
}

// --- Watch toggle ---

#[given("default settings")]
fn default_settings(world: &mut KotobaWorld) {
    let settings = KotobaWorld::default_settings();
    world.settings_store.seed(settings.clone());
    world.watch_switch = Some(WatchSwitch::new(settings.watch_on_start()));
}

#[when("the watch toggle hotkey fires")]
fn watch_toggle_fires(world: &mut KotobaWorld) {
    let switch = world.watch_switch.as_mut().expect("no watch switch");
    let now_active = switch.toggle();
    if !now_active {
        world.watch_state.reset();
    }
}

#[then("watching is active")]
fn watching_is_active(world: &mut KotobaWorld) {
    assert!(world.watch_switch.expect("no watch switch").is_active());
}

#[then("watching is inactive")]
fn watching_is_inactive(world: &mut KotobaWorld) {
    assert!(!world.watch_switch.expect("no watch switch").is_active());
}

// --- Translate dialogue ---

#[given(expr = "a translated dialogue pipeline targeting {string}")]
fn a_translate_pipeline(world: &mut KotobaWorld, langs: String) {
    world.target_langs = TargetLanguages::parse(&langs).expect("valid language list");
}

/// What the band is currently showing, if anything.
fn displayed(world: &KotobaWorld) -> Option<Subtitle> {
    match &world.last_translate {
        Some(Ok(Some(subtitle))) => Some(subtitle.clone()),
        Some(Ok(None)) | Some(Err(_)) | None => None,
    }
}

fn target_lang_vec(world: &KotobaWorld) -> Vec<LanguageCode> {
    std::iter::once(world.target_langs.primary().clone())
        .chain(world.target_langs.additional().iter().cloned())
        .collect()
}

/// Build a `Translations` for the world's primary language only.
fn primary_only(world: &KotobaWorld, text: &str) -> Translations {
    Translations::single(TranslatedLine::new(
        world.target_langs.primary().clone(),
        DialogueText::new(text).unwrap(),
    ))
}

#[given(expr = "the translator returns dialogue from {string} with text {string} and original {string}")]
fn translator_returns_full_dialogue(
    world: &mut KotobaWorld,
    speaker: String,
    text: String,
    original: String,
) {
    let subtitle = Subtitle::builder()
        .translations(primary_only(world, &text).with_primary_speaker(
            SpeakerName::new(&speaker).ok(),
        ))
        .original(OriginalText::new(&original).unwrap())
        .build();
    world.translator.returns(DialogueTranslation::Dialogue {
        detected_source_lang: Some(LanguageCode::japanese()),
        subtitle,
    });
}

#[given(expr = "the translator returns dialogue with text {string} and no speaker")]
fn translator_returns_speakerless(world: &mut KotobaWorld, text: String) {
    let subtitle = Subtitle::builder()
        .translations(primary_only(world, &text))
        .build();
    world.translator.returns(DialogueTranslation::Dialogue {
        detected_source_lang: Some(LanguageCode::japanese()),
        subtitle,
    });
}

fn translations_from_table(step: &Step) -> Translations {
    let rows = step.table().expect("a translations table").rows.iter();
    let lines: Vec<TranslatedLine> = rows
        .map(|row| {
            let lang = LanguageCode::new(row[0].trim()).expect("valid language code");
            let text = DialogueText::new(row[1].trim()).expect("non-empty text");
            TranslatedLine::new(lang, text)
        })
        .collect();
    Translations::new(lines).expect("at least one translation")
}

#[given(expr = "the translator returns dialogue from {string} with translations:")]
fn translator_returns_multi_language(world: &mut KotobaWorld, step: &Step, speaker: String) {
    let subtitle = Subtitle::builder()
        .translations(translations_from_table(step).with_primary_speaker(
            SpeakerName::new(&speaker).ok(),
        ))
        .build();
    world.translator.returns(DialogueTranslation::Dialogue {
        detected_source_lang: Some(LanguageCode::japanese()),
        subtitle,
    });
}

/// `| lang | speaker | text |` — the speaker column may be blank.
#[given(expr = "the translator returns dialogue with speakers and translations:")]
fn translator_returns_with_speakers(world: &mut KotobaWorld, step: &Step) {
    let rows = step.table().expect("a translations table").rows.iter();
    let lines: Vec<TranslatedLine> = rows
        .map(|row| {
            let lang = LanguageCode::new(row[0].trim()).expect("valid language code");
            let speaker = SpeakerName::new(row[1].trim()).ok();
            let text = DialogueText::new(row[2].trim()).expect("non-empty text");
            TranslatedLine::new(lang, text).with_speaker(speaker)
        })
        .collect();
    let subtitle = Subtitle::builder()
        .translations(Translations::new(lines).expect("at least one translation"))
        .build();
    world.translator.returns(DialogueTranslation::Dialogue {
        detected_source_lang: Some(LanguageCode::japanese()),
        subtitle,
    });
}

#[then(expr = "the revealed speaker for {string} is {string}")]
fn revealed_speaker_for(world: &mut KotobaWorld, lang: String, expected: String) {
    let code = LanguageCode::new(&lang).expect("valid language");
    let subtitle = world.last_subtitle();
    let line = subtitle
        .translations()
        .for_language(&code)
        .unwrap_or_else(|| panic!("no {lang} line"));
    assert_eq!(line.speaker().map(|s| s.as_str()), Some(expected.as_str()));
}

#[then(expr = "the revealed subtitle has no speaker for {string}")]
fn revealed_no_speaker_for(world: &mut KotobaWorld, lang: String) {
    let code = LanguageCode::new(&lang).expect("valid language");
    let subtitle = world.last_subtitle();
    let line = subtitle
        .translations()
        .for_language(&code)
        .unwrap_or_else(|| panic!("no {lang} line"));
    assert!(line.speaker().is_none());
}

#[then(expr = "the revealed subtitle has {int} translation lines")]
fn revealed_subtitle_translation_count(world: &mut KotobaWorld, expected: usize) {
    assert_eq!(world.last_subtitle().translations().count(), expected);
}

#[then(expr = "the revealed translation for {string} is {string}")]
fn revealed_translation_for(world: &mut KotobaWorld, lang: String, expected: String) {
    let code = LanguageCode::new(&lang).expect("valid language");
    let subtitle = world.last_subtitle();
    let line = subtitle
        .translations()
        .for_language(&code)
        .unwrap_or_else(|| panic!("no {lang} line in {:?}", subtitle.translations()));
    assert_eq!(line.text().as_str(), expected);
}

#[then(expr = "the primary revealed translation is in {string}")]
fn primary_translation_language(world: &mut KotobaWorld, expected: String) {
    assert_eq!(
        world.last_subtitle().translations().primary().language().as_str(),
        expected
    );
}

#[given("the translator reports no dialogue")]
fn translator_reports_no_dialogue(world: &mut KotobaWorld) {
    world.translator.returns(DialogueTranslation::NoDialogue {
        detected_source_lang: None,
    });
}

#[given("the translator fails")]
fn translator_fails(world: &mut KotobaWorld) {
    world
        .translator
        .fails_with(TranslateError::Http("boom".into()));
}

#[given("the translator streams the partials:")]
fn translator_streams_partials(world: &mut KotobaWorld, step: &Step) {
    let table = step.table.as_ref().expect("expected a data table");
    for row in &table.rows {
        world.translator.streams_partial(PartialDialogue {
            speaker: None,
            original: None,
            translation_so_far: row[0].clone(),
        });
    }
}

#[given(expr = "the translator streams a partial with speaker {string} and text {string}")]
fn translator_streams_partial_with_speaker(
    world: &mut KotobaWorld,
    speaker: String,
    text: String,
) {
    world.translator.streams_partial(PartialDialogue {
        speaker: Some(speaker),
        original: None,
        translation_so_far: text,
    });
}

#[given(expr = "the final translation is delayed by {int} milliseconds")]
fn final_translation_delayed(world: &mut KotobaWorld, ms: u64) {
    world.translator.delays_final_by_ms(ms);
}

#[when("the frame is translated and revealed")]
async fn frame_translated_and_revealed(world: &mut KotobaWorld) {
    let screenshot = Screenshot::new(vec![7, 7, 7, 7], 1920, 1080).unwrap();
    let use_case = TranslateDialogue::new(
        Arc::clone(&world.translator) as Arc<dyn DialogueTranslator>,
        Arc::clone(&world.renderer) as Arc<dyn SubtitleRenderer>,
    )
    .with_cache(Arc::clone(&world.translation_cache) as Arc<dyn TranslationCache>);
    let view = RevealView {
        viewport_w: TEST_VIEWPORT_W,
        viewport_h: TEST_VIEWPORT_H,
        speed: world.reveal_speed.unwrap_or(TypewriterSpeed::Immediate),
        show_original: true,
        auto_hide: world.auto_hide,
    };
    let shown = displayed(world);
    let result = use_case
        .run(
            &screenshot,
            &target_lang_vec(world),
            None,
            view,
            &mut world.session,
            shown,
            world.ocr_text.as_deref(),
        )
        .await;
    world.last_translate = Some(result);
}

#[given(expr = "showing the overlay takes {int} milliseconds")]
fn overlay_show_takes_ms(world: &mut KotobaWorld, ms: u64) {
    world.overlay_delays.set_show_ms(ms);
}

/// Mirrors what `run_translation_job` does when newer text arrives: the
/// in-flight reveal future is simply dropped, mid-await.
///
/// Deterministic by construction — poll once (the overlay's show delay
/// guarantees that poll suspends), then drop. A wall-clock timeout would be
/// racy here: `tokio::time::timeout` polls the inner future first, so a task
/// descheduled past the delay reports success despite the deadline.
#[when("a reveal is cancelled while the overlay is mid-show")]
async fn reveal_cancelled_mid_show(world: &mut KotobaWorld) {
    let screenshot = Screenshot::new(vec![7, 7, 7, 7], 1920, 1080).unwrap();
    let use_case = TranslateDialogue::new(
        Arc::clone(&world.translator) as Arc<dyn DialogueTranslator>,
        Arc::clone(&world.renderer) as Arc<dyn SubtitleRenderer>,
    )
    .with_cache(Arc::clone(&world.translation_cache) as Arc<dyn TranslationCache>);
    let view = RevealView {
        viewport_w: TEST_VIEWPORT_W,
        viewport_h: TEST_VIEWPORT_H,
        speed: world.reveal_speed.unwrap_or(TypewriterSpeed::Immediate),
        show_original: true,
        auto_hide: world.auto_hide,
    };
    let langs = target_lang_vec(world);
    let shown = displayed(world);
    let mut job = Box::pin(use_case.run(
        &screenshot,
        &langs,
        None,
        view,
        &mut world.session,
        shown,
        world.ocr_text.as_deref(),
    ));
    let first = futures::poll!(job.as_mut());
    assert!(
        first.is_pending(),
        "the reveal completed on its first poll — nothing was cancelled: {first:?}"
    );
    drop(job);
}

#[then("the overlay shows a subtitle")]
fn overlay_shows_subtitle(world: &mut KotobaWorld) {
    assert!(world.session.is_visible());
    assert!(world.renderer.call_count() > 0);
}

#[then(expr = "the revealed subtitle speaker is {string}")]
fn revealed_subtitle_speaker(world: &mut KotobaWorld, expected: String) {
    let subtitle = world.last_subtitle();
    assert_eq!(
        subtitle.speaker().map(|s| s.as_str()),
        Some(expected.as_str())
    );
}

#[then(expr = "the revealed subtitle dialogue is {string}")]
fn revealed_subtitle_dialogue(world: &mut KotobaWorld, expected: String) {
    assert_eq!(world.last_subtitle().dialogue().as_str(), expected);
}

#[then(expr = "the revealed subtitle original is {string}")]
fn revealed_subtitle_original(world: &mut KotobaWorld, expected: String) {
    let subtitle = world.last_subtitle();
    assert_eq!(
        subtitle.original().map(|o| o.as_str()),
        Some(expected.as_str())
    );
}

#[then("the revealed subtitle has no speaker")]
fn revealed_subtitle_no_speaker(world: &mut KotobaWorld) {
    assert!(world.last_subtitle().speaker().is_none());
}

fn overlay_frame_count(world: &KotobaWorld) -> usize {
    let log = world.overlay_log.lock().unwrap();
    log.shows.len() + log.updates.len()
}

#[then(expr = "the overlay has received exactly {int} frame")]
fn overlay_frames_exactly(world: &mut KotobaWorld, expected: usize) {
    assert_eq!(
        overlay_frame_count(world),
        expected,
        "the band was redrawn when it should have been left alone"
    );
}

#[then(expr = "the overlay has received more than {int} frame")]
fn overlay_frames_more_than(world: &mut KotobaWorld, floor: usize) {
    let got = overlay_frame_count(world);
    assert!(
        got > floor,
        "expected the band to be redrawn, but it received {got} frames"
    );
}

#[then("the overlay was never touched")]
fn overlay_never_touched(world: &mut KotobaWorld) {
    let log = world.overlay_log.lock().unwrap();
    assert!(log.shows.is_empty());
    assert!(log.updates.is_empty());
    assert_eq!(log.hides, 0);
}

#[then("the translation fails")]
fn translation_fails(world: &mut KotobaWorld) {
    assert!(matches!(world.last_translate, Some(Err(_))));
}

#[then("the overlay still shows the previous subtitle")]
fn overlay_still_shows_previous(world: &mut KotobaWorld) {
    assert!(world.session.is_visible());
    let log = world.overlay_log.lock().unwrap();
    assert_eq!(log.hides, 0);
}

#[then("the renderer reveal sequence never goes backwards")]
fn reveal_sequence_monotonic(world: &mut KotobaWorld) {
    let calls = world.renderer.calls();
    assert!(!calls.is_empty(), "renderer was never called");
    for pair in calls.windows(2) {
        assert!(
            pair[0].revealed <= pair[1].revealed,
            "reveal went backwards: {} -> {}",
            pair[0].revealed,
            pair[1].revealed
        );
    }
}

#[then("the final render reveals the full dialogue")]
fn final_render_full_dialogue(world: &mut KotobaWorld) {
    let expected = world.last_subtitle().dialogue().as_str().to_owned();
    let calls = world.renderer.calls();
    let last = calls.last().expect("renderer was never called");
    assert_eq!(last.dialogue, expected);
    assert_eq!(last.revealed, expected.chars().count());
}

#[then(expr = "the first render used the partial text {string}")]
fn first_render_partial_text(world: &mut KotobaWorld, expected: String) {
    let calls = world.renderer.calls();
    let first = calls.first().expect("renderer was never called");
    assert_eq!(first.dialogue, expected);
}

#[then(expr = "the first render already showed speaker {string}")]
fn first_render_speaker(world: &mut KotobaWorld, expected: String) {
    let calls = world.renderer.calls();
    let first = calls.first().expect("renderer was never called");
    assert_eq!(first.speaker.as_deref(), Some(expected.as_str()));
}

#[then("some render happened before the final translation arrived")]
fn some_render_before_final(world: &mut KotobaWorld) {
    let final_dialogue = world.last_subtitle().dialogue().as_str().to_owned();
    let calls = world.renderer.calls();
    assert!(
        calls.iter().any(|c| c.dialogue != final_dialogue),
        "no render used partial text"
    );
}

#[when("the frame is translated with game context")]
async fn frame_translated_with_game_context(world: &mut KotobaWorld) {
    let screenshot = Screenshot::new(vec![7, 7, 7, 7], 1920, 1080).unwrap();
    let use_case = TranslateDialogue::new(
        Arc::clone(&world.translator) as Arc<dyn DialogueTranslator>,
        Arc::clone(&world.renderer) as Arc<dyn SubtitleRenderer>,
    )
    .with_cache(Arc::clone(&world.translation_cache) as Arc<dyn TranslationCache>);
    let view = RevealView {
        viewport_w: TEST_VIEWPORT_W,
        viewport_h: TEST_VIEWPORT_H,
        speed: world.reveal_speed.unwrap_or(TypewriterSpeed::Immediate),
        show_original: true,
        auto_hide: world.auto_hide,
    };
    let game = world.game_probe.current().ok().flatten();
    let shown = displayed(world);
    let result = use_case
        .run(
            &screenshot,
            &target_lang_vec(world),
            game.as_ref(),
            view,
            &mut world.session,
            shown,
            world.ocr_text.as_deref(),
        )
        .await;
    world.last_translate = Some(result);
}

// --- Game context ---

#[given(expr = "the focused window is process {string} titled {string}")]
fn focused_window_is(world: &mut KotobaWorld, process: String, title: String) {
    let context = GameContext::new(
        Some(ProcessName::new(&process).unwrap()),
        Some(WindowTitle::new(&title).unwrap()),
    )
    .unwrap();
    world.game_probe.set_focused(context);
}

#[given("the platform cannot identify the focused window")]
fn focused_window_unavailable(world: &mut KotobaWorld) {
    world.game_probe.set_unavailable();
}

#[then(expr = "the translator saw process {string}")]
fn translator_saw_process(world: &mut KotobaWorld, expected: String) {
    assert_eq!(world.translator.last_game_process(), Some(expected));
}

#[then(expr = "the translator saw title {string}")]
fn translator_saw_title(world: &mut KotobaWorld, expected: String) {
    assert_eq!(world.translator.last_game_title(), Some(expected));
}

#[then("the translator saw no game context")]
fn translator_saw_no_game(world: &mut KotobaWorld) {
    assert_eq!(world.translator.last_game_process(), None);
    assert_eq!(world.translator.last_game_title(), None);
}

// --- Provider factory ---

fn parse_provider(raw: &str) -> ProviderKind {
    match raw {
        "OpenAI" => ProviderKind::OpenAi,
        "OpenRouter" => ProviderKind::OpenRouter,
        other => panic!("unknown provider {other:?}"),
    }
}

#[given(expr = "a provider config for {word}")]
fn provider_config_for(world: &mut KotobaWorld, provider: String) {
    world.provider_config = Some(ProviderConfig::default_for(parse_provider(&provider)));
}

#[given(expr = "a provider config for {word} with base URL {string}")]
fn provider_config_with_base_url(world: &mut KotobaWorld, provider: String, base_url: String) {
    let config = ProviderConfig::default_for(parse_provider(&provider))
        .with_base_url(BaseUrl::new(&base_url).unwrap());
    world.provider_config = Some(config);
}

#[given(expr = "a provider config for {word} with model {string}")]
fn provider_config_with_model(world: &mut KotobaWorld, provider: String, model: String) {
    let config = ProviderConfig::default_for(parse_provider(&provider))
        .with_model(ModelName::new(&model).unwrap());
    world.provider_config = Some(config);
}

#[when("the translator is built")]
fn translator_is_built(world: &mut KotobaWorld) {
    let config = world.provider_config.as_ref().expect("no provider config");
    let translator =
        build_translator(config, ApiKey::new("sk-test").unwrap(), None).expect("factory failed");
    world.built_translator = Some(translator);
}

#[then(expr = "the translator endpoint is {string}")]
fn translator_endpoint_is(world: &mut KotobaWorld, expected: String) {
    let translator = world.built_translator.as_ref().expect("not built");
    assert_eq!(translator.endpoint(), expected);
}

#[then(expr = "the translator model is {string}")]
fn translator_model_is(world: &mut KotobaWorld, expected: String) {
    let translator = world.built_translator.as_ref().expect("not built");
    assert_eq!(translator.model_name().as_str(), expected);
}

// --- API key resolution ---

#[given(expr = "the keyring holds an OpenAI API key {string}")]
fn keyring_holds_key(world: &mut KotobaWorld, key: String) {
    world
        .secret_store
        .set(
            &SecretRef::for_provider(ProviderKind::OpenAi),
            &ApiKey::new(&key).unwrap(),
        )
        .unwrap();
}

#[given(expr = "the environment provides an OpenAI API key {string}")]
fn env_provides_key(world: &mut KotobaWorld, key: String) {
    world.env_key = Some(key);
}

#[when(expr = "the API key is resolved for {word}")]
fn api_key_resolved_for(world: &mut KotobaWorld, provider: String) {
    let kind = parse_provider(&provider);
    let env_value = match kind {
        ProviderKind::OpenAi => world.env_key.clone(),
        ProviderKind::OpenRouter => None,
    };
    world.last_resolve = Some(resolve_api_key(kind, env_value, world.secret_store.as_ref()));
}

#[then(expr = "the resolved key is {string} from the environment")]
fn resolved_key_from_env(world: &mut KotobaWorld, expected: String) {
    match &world.last_resolve {
        Some(Ok((key, KeySource::Env))) => assert_eq!(key.expose(), expected),
        other => panic!("expected env-sourced key, got {other:?}"),
    }
}

#[then(expr = "the resolved key is {string} from the keychain")]
fn resolved_key_from_keyring(world: &mut KotobaWorld, expected: String) {
    match &world.last_resolve {
        Some(Ok((key, KeySource::Keyring))) => assert_eq!(key.expose(), expected),
        other => panic!("expected keyring-sourced key, got {other:?}"),
    }
}

#[then(expr = "key resolution fails mentioning {string}")]
fn key_resolution_fails_mentioning(world: &mut KotobaWorld, needle: String) {
    match &world.last_resolve {
        Some(Err(e)) => assert!(
            e.to_string().contains(&needle),
            "error {e:?} does not mention {needle:?}"
        ),
        other => panic!("expected resolution failure, got {other:?}"),
    }
}

#[when(expr = "an OpenAI API key {string} is stored")]
fn api_key_stored(world: &mut KotobaWorld, key: String) {
    world
        .secret_store
        .set(
            &SecretRef::for_provider(ProviderKind::OpenAi),
            &ApiKey::new(&key).unwrap(),
        )
        .unwrap();
}

#[then("the keyring holds an OpenAI key")]
fn keyring_holds_openai_key(world: &mut KotobaWorld) {
    let stored = world
        .secret_store
        .get(&SecretRef::for_provider(ProviderKind::OpenAi))
        .unwrap();
    assert!(stored.is_some());
}

#[when("the OpenAI API key is deleted")]
fn api_key_deleted(world: &mut KotobaWorld) {
    world
        .secret_store
        .delete(&SecretRef::for_provider(ProviderKind::OpenAi))
        .unwrap();
}

#[then("the keyring holds no OpenAI key")]
fn keyring_holds_no_key(world: &mut KotobaWorld) {
    let stored = world
        .secret_store
        .get(&SecretRef::for_provider(ProviderKind::OpenAi))
        .unwrap();
    assert!(stored.is_none());
}

// --- Glossary ---

#[given(expr = "a glossary mapping {string} to {string} with note {string}")]
fn glossary_mapping(world: &mut KotobaWorld, source: String, target: String, note: String) {
    world.glossary = Some(Glossary::new(vec![
        GlossaryEntry::new(&source, &target, Some(&note)).unwrap(),
    ]));
}

#[given("an empty glossary")]
fn empty_glossary(world: &mut KotobaWorld) {
    world.glossary = Some(Glossary::default());
}

#[then(expr = "the glossary preamble contains {string}")]
fn glossary_preamble_contains(world: &mut KotobaWorld, needle: String) {
    let glossary = world.glossary.as_ref().expect("no glossary");
    let preamble = glossary_preamble(glossary, "en");
    assert!(preamble.contains(&needle));
}

#[then("the glossary preamble is empty")]
fn glossary_preamble_is_empty(world: &mut KotobaWorld) {
    let glossary = world.glossary.as_ref().expect("no glossary");
    assert_eq!(glossary_preamble(glossary, "en"), "");
}

// --- Settings drafts ---

#[given("a settings draft from the persisted settings")]
fn draft_from_persisted(world: &mut KotobaWorld) {
    let settings = world
        .settings_store
        .snapshot()
        .expect("no persisted settings");
    world.draft = Some(DraftSettings::from_settings(&settings));
}

fn draft(world: &mut KotobaWorld) -> &mut DraftSettings {
    world.draft.as_mut().expect("no settings draft")
}

#[when(expr = "the draft target language is changed to {string}")]
fn draft_target_language_changed(world: &mut KotobaWorld, lang: String) {
    draft(world).target_language = lang;
}

#[when(expr = "the draft translate hotkey is changed to {string}")]
fn draft_translate_hotkey_changed(world: &mut KotobaWorld, raw: String) {
    draft(world).translate_hotkey = raw;
}

#[when(expr = "the draft base URL is changed to {string}")]
fn draft_base_url_changed(world: &mut KotobaWorld, raw: String) {
    draft(world).base_url = raw;
}

#[when(expr = "the draft provider is switched to {word}")]
fn draft_provider_switched(world: &mut KotobaWorld, provider: String) {
    let kind = parse_provider(&provider);
    draft(world).switch_provider(kind);
}

#[when(expr = "the draft reveal speed is changed to {word}")]
fn draft_reveal_speed_changed(world: &mut KotobaWorld, speed: String) {
    draft(world).reveal_speed = parse_speed(&speed);
}

#[when("the draft is saved")]
async fn draft_is_saved(world: &mut KotobaWorld) {
    let settings = world
        .draft
        .as_ref()
        .expect("no settings draft")
        .try_into_settings()
        .expect("draft must be valid to save");
    world
        .settings_store
        .save(&settings)
        .await
        .expect("save failed");
}

#[then("the draft cannot be saved")]
fn draft_cannot_be_saved(world: &mut KotobaWorld) {
    let result = world
        .draft
        .as_ref()
        .expect("no settings draft")
        .try_into_settings();
    assert!(result.is_err(), "expected the draft to be invalid");
}

#[then("the draft reports an error on the translate hotkey field")]
fn draft_reports_translate_hotkey_error(world: &mut KotobaWorld) {
    let error = draft(world).field_error(DraftField::TranslateHotkey);
    assert!(error.is_some());
}

#[then(expr = "the persisted target language is {string}")]
fn persisted_target_language_is(world: &mut KotobaWorld, expected: String) {
    let persisted = world
        .settings_store
        .snapshot()
        .expect("no settings persisted");
    assert_eq!(persisted.target_language().as_str(), expected);
}

#[then(expr = "the draft base URL is {string}")]
fn draft_base_url_is(world: &mut KotobaWorld, expected: String) {
    assert_eq!(draft(world).base_url, expected);
}

#[then(expr = "the draft model is {string}")]
fn draft_model_is(world: &mut KotobaWorld, expected: String) {
    assert_eq!(draft(world).model, expected);
}

// --- Dismiss ---

#[when("the overlay is dismissed")]
async fn overlay_dismissed(world: &mut KotobaWorld) {
    Dismiss::run(&mut world.session).await.expect("dismiss failed");
}

#[then("the overlay is hidden")]
fn overlay_is_hidden(world: &mut KotobaWorld) {
    assert!(!world.session.is_visible());
}

// --- Session transcript & Anki export ---

#[given(expr = "a session transcript recorder for source language {string}")]
fn transcript_recorder(world: &mut KotobaWorld, lang: String) {
    world.transcript_store = Arc::new(FakeTranscriptStore::new());
    world.transcript_recorder = Some(RecordTranscript::new(
        Arc::clone(&world.transcript_store) as Arc<dyn TranscriptStore>,
    ));
    world.transcript_source = Some(LanguageCode::new(&lang).expect("source language"));
}

fn transcript_subtitle(
    original: &str,
    speaker: Option<&str>,
    lines: Vec<(&str, &str)>,
) -> Subtitle {
    let translations = Translations::new(
        lines
            .into_iter()
            .map(|(lang, text)| {
                TranslatedLine::new(
                    LanguageCode::new(lang).expect("line language"),
                    DialogueText::new(text).expect("line text"),
                )
            })
            .collect(),
    )
    .expect("translations")
    .with_primary_speaker(speaker.map(|s| SpeakerName::new(s).expect("speaker")));
    Subtitle::builder()
        .translations(translations)
        .original(OriginalText::new(original).expect("original"))
        .build()
}

async fn record_line(world: &mut KotobaWorld, subtitle: Subtitle) {
    let source = world
        .transcript_source
        .clone()
        .expect("no transcript recorder configured");
    world
        .transcript_recorder
        .as_mut()
        .expect("no transcript recorder configured")
        .record(&source, &subtitle)
        .await
        .expect("recording failed");
}

#[given(expr = "a line originally {string} translated to en {string} and ru {string} is recorded")]
#[when(expr = "a line originally {string} translated to en {string} and ru {string} is recorded")]
async fn record_line_en_ru(world: &mut KotobaWorld, original: String, en: String, ru: String) {
    let subtitle = transcript_subtitle(
        &original,
        None,
        vec![("en", en.as_str()), ("ru", ru.as_str())],
    );
    record_line(world, subtitle).await;
}

#[given(expr = "a line originally {string} translated to en {string} is recorded")]
#[when(expr = "a line originally {string} translated to en {string} is recorded")]
async fn record_line_en(world: &mut KotobaWorld, original: String, en: String) {
    let subtitle = transcript_subtitle(&original, None, vec![("en", en.as_str())]);
    record_line(world, subtitle).await;
}

#[given(
    expr = "a line originally {string} spoken by {string} translated to en {string} is recorded"
)]
#[when(
    expr = "a line originally {string} spoken by {string} translated to en {string} is recorded"
)]
async fn record_line_spoken_en(
    world: &mut KotobaWorld,
    original: String,
    speaker: String,
    en: String,
) {
    let subtitle = transcript_subtitle(&original, Some(&speaker), vec![("en", en.as_str())]);
    record_line(world, subtitle).await;
}

#[then(expr = "the transcript holds {int} entry")]
#[then(expr = "the transcript holds {int} entries")]
fn transcript_holds(world: &mut KotobaWorld, expected: usize) {
    assert_eq!(world.transcript_store.count(), expected);
}

fn parse_directions(spec: &str) -> Vec<CardDirection> {
    spec.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|pair| {
            let (front, back) = pair.split_once("->").expect("direction as front->back");
            CardDirection::new(
                LanguageCode::new(front.trim()).expect("front language"),
                LanguageCode::new(back.trim()).expect("back language"),
            )
            .expect("direction")
        })
        .collect()
}

#[when(expr = "cards are built for directions {string}")]
async fn cards_built(world: &mut KotobaWorld, spec: String) {
    let entries: Vec<TranscriptEntry> = world
        .transcript_store
        .load()
        .await
        .expect("transcript load");
    world.built_cards = build_anki_cards(&entries, &parse_directions(&spec));
}

#[then(expr = "{int} card is built")]
#[then(expr = "{int} cards are built")]
fn cards_built_count(world: &mut KotobaWorld, expected: usize) {
    assert_eq!(world.built_cards.len(), expected, "{:?}", world.built_cards);
}

#[then(expr = "a card reads {string} on the front and {string} on the back")]
fn a_card_reads(world: &mut KotobaWorld, front: String, back: String) {
    assert!(
        world
            .built_cards
            .iter()
            .any(|c| c.front().as_str() == front && c.back().as_str() == back),
        "no card {front:?} -> {back:?} in {:?}",
        world.built_cards
    );
}

async fn export_cards(world: &mut KotobaWorld, deck: &str, audio: CardAudio) {
    let use_case = ExportAnki::new(
        Arc::clone(&world.speech) as Arc<dyn SpeechSynthesizer>,
        Arc::clone(&world.card_exporter) as Arc<dyn CardExporter>,
    );
    let deck = DeckName::new(deck).expect("deck name");
    world.last_export = Some(use_case.run(&world.built_cards, &deck, audio).await);
}

#[when(expr = "the cards are exported to deck {string} with front audio")]
async fn cards_exported_with_audio(world: &mut KotobaWorld, deck: String) {
    export_cards(world, &deck, CardAudio::FrontVoice).await;
}

#[when(expr = "the cards are exported to deck {string} without audio")]
async fn cards_exported_without_audio(world: &mut KotobaWorld, deck: String) {
    export_cards(world, &deck, CardAudio::Silent).await;
}

#[then(expr = "the exporter received {int} note in deck {string}")]
#[then(expr = "the exporter received {int} notes in deck {string}")]
fn exporter_received(world: &mut KotobaWorld, expected: usize, deck: String) {
    let notes = world.card_exporter.notes();
    assert_eq!(notes.len(), expected, "{notes:?}");
    assert!(notes.iter().all(|n| n.deck == deck), "{notes:?}");
}

#[then("every exported note carries audio voicing its front text")]
fn notes_carry_front_audio(world: &mut KotobaWorld) {
    for note in world.card_exporter.notes() {
        let language = LanguageCode::new(&note.front_language).expect("note language");
        let text = DialogueText::new(&note.front).expect("note front");
        assert_eq!(
            note.audio.as_deref(),
            Some(fake_voice_bytes(&language, &text).as_slice()),
            "note {:?} does not voice its front",
            note.front
        );
    }
}

#[then("no exported note carries audio")]
fn notes_carry_no_audio(world: &mut KotobaWorld) {
    assert!(world.card_exporter.notes().iter().all(|n| n.audio.is_none()));
}

#[then(expr = "speech was synthesized {int} time")]
#[then(expr = "speech was synthesized {int} times")]
fn speech_call_count(world: &mut KotobaWorld, expected: usize) {
    assert_eq!(world.speech.call_count(), expected);
}

#[given(expr = "Anki already holds a note fronted {string}")]
fn anki_already_holds(world: &mut KotobaWorld, front: String) {
    world.card_exporter.pretend_note_exists(&front);
}

#[then("the exporter was told the batch is complete")]
fn exporter_finished(world: &mut KotobaWorld) {
    assert_eq!(world.card_exporter.finished_decks().len(), 1);
}

fn export_report(world: &KotobaWorld) -> ExportReport {
    world
        .last_export
        .clone()
        .expect("no export ran")
        .expect("export failed")
}

#[then(expr = "the export report counts {int} added")]
fn report_counts_added(world: &mut KotobaWorld, added: usize) {
    assert_eq!(export_report(world).added, added);
}

#[then(expr = "the export report counts {int} added and {int} duplicate")]
fn report_counts_added_and_duplicate(world: &mut KotobaWorld, added: usize, duplicates: usize) {
    let report = export_report(world);
    assert_eq!((report.added, report.duplicates), (added, duplicates));
}

// --- AI revision ---

#[given(expr = "the judge deems {string} game chrome")]
fn judge_deems_chrome(world: &mut KotobaWorld, original: String) {
    world.judge.deem_chrome(&original);
}

#[when("the transcript is revised")]
async fn transcript_revised(world: &mut KotobaWorld) {
    let entries: Vec<TranscriptEntry> = world
        .transcript_store
        .load()
        .await
        .expect("transcript load");
    let revise = ReviseTranscript::new(Arc::clone(&world.judge) as Arc<dyn DialogueJudge>);
    let verdicts = revise.run(&entries).await.expect("revision failed");
    world.last_revision = entries.into_iter().zip(verdicts).collect();
}

fn revision_verdict(world: &KotobaWorld, original: &str) -> LineVerdict {
    world
        .last_revision
        .iter()
        .find(|(entry, _)| entry.identity() == original)
        .map(|(_, verdict)| *verdict)
        .unwrap_or_else(|| panic!("no revised line {original:?}"))
}

#[then(expr = "the revision drops {string}")]
fn revision_drops(world: &mut KotobaWorld, original: String) {
    assert_eq!(revision_verdict(world, &original), LineVerdict::Noise);
}

#[then(expr = "the revision keeps {string}")]
fn revision_keeps(world: &mut KotobaWorld, original: String) {
    assert_eq!(revision_verdict(world, &original), LineVerdict::Dialogue);
}

#[then(expr = "the judge was consulted on {int} lines")]
fn judge_consulted(world: &mut KotobaWorld, expected: usize) {
    assert_eq!(world.judge.asked_count(), expected);
}

#[tokio::main]
async fn main() {
    KotobaWorld::run("tests/features").await;
}
