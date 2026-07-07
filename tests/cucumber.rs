#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod fakes;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use cucumber::{World, gherkin::Step, given, then, when};

use kotoba::adapters::api_key::{KeySource, ResolveKeyError, resolve_api_key};
use kotoba::adapters::llm::{OpenAiCompatible, build as build_translator, glossary_preamble};
use kotoba::adapters::settings_ui::draft::{DraftField, DraftSettings};
use kotoba::domain::dialogue::DialogueTranslation;
use kotoba::domain::game_context::{GameContext, ProcessName, WindowTitle};
use kotoba::domain::glossary::{Glossary, GlossaryEntry};
use kotoba::domain::hotkey::HotkeyCombo;
use kotoba::domain::language::LanguageCode;
use kotoba::domain::provider::{ApiKey, BaseUrl, ProviderConfig, ProviderKind, SecretRef};
use kotoba::domain::settings::ModelName;
use kotoba::domain::screenshot::Screenshot;
use kotoba::domain::settings::Settings;
use kotoba::domain::subtitle::{DialogueText, OriginalText, SpeakerName, Subtitle};
use kotoba::domain::typewriter::{Typewriter, TypewriterSpeed};
use kotoba::domain::usecase::cycle_speed::{CycleSpeed, CycleSpeedError};
use kotoba::domain::usecase::dismiss::Dismiss;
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

use fakes::capture_fake::FakeScreenCapture;
use fakes::change_detector_fake::FakeChangeDetector;
use fakes::game_probe_fake::FakeGameContextProbe;
use fakes::ocr_fake::FakeOcr;
use fakes::secret_store_fake::FakeSecretStore;
use fakes::overlay_fake::{OverlayCallLog, new_handle};
use fakes::renderer_fake::FakeSubtitleRenderer;
use fakes::settings_fake::InMemorySettingsStore;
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
    session: OverlaySession,
    settings_store: Arc<InMemorySettingsStore>,
    watch_config: WatchConfig,
    watch_state: WatchState,
    watch_switch: Option<WatchSwitch>,
    last_watch: Option<Result<WatchOutcome, WatchError>>,
    target_lang: LanguageCode,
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
}

impl KotobaWorld {
    fn initial() -> Self {
        let (hidden, overlay_log) = new_handle();
        Self {
            typewriter: None,
            reveal_speed: None,
            capture: Arc::new(FakeScreenCapture::new()),
            ocr: Arc::new(FakeOcr::new()),
            change_detector: Arc::new(FakeChangeDetector::new()),
            translator: Arc::new(FakeDialogueTranslator::new()),
            renderer: Arc::new(FakeSubtitleRenderer::new()),
            overlay_log,
            session: OverlaySession::new(hidden),
            settings_store: Arc::new(InMemorySettingsStore::empty()),
            watch_config: WatchConfig::default(),
            watch_state: WatchState::new(),
            watch_switch: None,
            last_watch: None,
            target_lang: LanguageCode::english(),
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
fn a_translate_pipeline(world: &mut KotobaWorld, lang: String) {
    world.target_lang = LanguageCode::new(&lang).expect("valid language");
}

#[given(expr = "the translator returns dialogue from {string} with text {string} and original {string}")]
fn translator_returns_full_dialogue(
    world: &mut KotobaWorld,
    speaker: String,
    text: String,
    original: String,
) {
    let subtitle = Subtitle::builder()
        .speaker(SpeakerName::new(&speaker).unwrap())
        .dialogue(DialogueText::new(&text).unwrap())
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
        .dialogue(DialogueText::new(&text).unwrap())
        .build();
    world.translator.returns(DialogueTranslation::Dialogue {
        detected_source_lang: Some(LanguageCode::japanese()),
        subtitle,
    });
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
    );
    let view = RevealView {
        viewport_w: TEST_VIEWPORT_W,
        viewport_h: TEST_VIEWPORT_H,
        speed: world.reveal_speed.unwrap_or(TypewriterSpeed::Immediate),
        show_original: true,
        auto_hide: world.auto_hide,
    };
    let result = use_case
        .run(
            &screenshot,
            &world.target_lang,
            None,
            view,
            &mut world.session,
        )
        .await;
    world.last_translate = Some(result);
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
    );
    let view = RevealView {
        viewport_w: TEST_VIEWPORT_W,
        viewport_h: TEST_VIEWPORT_H,
        speed: world.reveal_speed.unwrap_or(TypewriterSpeed::Immediate),
        show_original: true,
        auto_hide: world.auto_hide,
    };
    let game = world.game_probe.current().ok().flatten();
    let result = use_case
        .run(
            &screenshot,
            &world.target_lang,
            game.as_ref(),
            view,
            &mut world.session,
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

#[tokio::main]
async fn main() {
    KotobaWorld::run("tests/features").await;
}
