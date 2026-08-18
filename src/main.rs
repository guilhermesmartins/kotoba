use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use clap::Parser;

use kotoba::adapters::api_key::resolve_api_key;
use kotoba::adapters::capture_fixture::{FixtureFrame, FixtureScreenCapture};
use kotoba::adapters::capture_xcap::XcapScreenCapture;
#[cfg(target_os = "windows")]
use kotoba::adapters::change_detector::DxgiChangeDetector;
use kotoba::adapters::change_detector::{HashChangeConfig, HashChangeDetector};
use kotoba::adapters::game_context_active_win::ActiveWinProbe;
use kotoba::adapters::glossary_fs::FsGlossaryStore;
use kotoba::adapters::hotkey_global::GlobalHotkeyListener;
use kotoba::adapters::llm;
use kotoba::adapters::monitor_xcap::XcapMonitorRegistry;
use kotoba::adapters::overlay_window;
use kotoba::adapters::overlay_window::BAND_HEIGHT_RATIO;
use kotoba::adapters::luma_grid_hasher::LumaGridHasher;
use kotoba::adapters::secret_keyring::KeyringSecretStore;
use kotoba::adapters::settings_fs::FsSettingsStore;
use kotoba::adapters::transcript_fs::FsTranscriptStore;
use kotoba::adapters::subtitle::BandRenderer;
use kotoba::cli::Cli;
use kotoba::domain::dialogue::DialogueTranslation;
use kotoba::domain::game_context::GameContext;
use kotoba::domain::glossary::Glossary;
use kotoba::domain::hotkey::HotkeyCombo;
use kotoba::domain::language::{LanguageCode, TargetLanguages};
use kotoba::domain::monitor::{MonitorInfo, MonitorSelection};
use kotoba::domain::provider::{ApiKey, BaseUrl, ProviderConfig, ProviderKind, SecretRef};
use kotoba::domain::screenshot::Screenshot;
use kotoba::domain::settings::{ModelName, Settings};
use kotoba::domain::subtitle::Subtitle;
use kotoba::domain::typewriter::{RevealProgress, TypewriterSpeed};
use kotoba::domain::usecase::cycle_speed::CycleSpeed;
use kotoba::domain::usecase::record_transcript::RecordTranscript;
use kotoba::domain::usecase::translate_dialogue::{RevealView, TranslateDialogue};
use kotoba::domain::usecase::watch::{Watch, WatchConfig, WatchOutcome, WatchState};
use kotoba::ports::change_detector::ChangeDetector;
use kotoba::ports::dialogue_translator::DialogueTranslator;
use kotoba::ports::game_context_probe::GameContextProbe;
use kotoba::ports::glossary_store::GlossaryStore;
use kotoba::ports::hotkey_listener::{HotkeyEvent, HotkeyListener};
use kotoba::ports::monitor_registry::MonitorRegistry;
use kotoba::ports::on_device_ocr::OnDeviceOcr;
use kotoba::ports::overlay_window::{OverlayHidden, OverlaySession};
use kotoba::ports::perceptual_hasher::PerceptualHasher;
use kotoba::ports::screen_capture::ScreenCapture;
use kotoba::ports::secret_store::SecretStore;
use kotoba::ports::settings_store::SettingsStore;
use kotoba::ports::subtitle_renderer::SubtitleRenderer;
use kotoba::ports::transcript_store::TranscriptStore;

const DEFAULT_FONT_MACOS: &str = "/System/Library/Fonts/Supplemental/Arial Unicode.ttf";

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let to_stderr = cli.self_test_auto_detect.is_some() || cli.translate_fixture.is_some();
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,kotoba=debug"));
    let fmt = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .compact();
    if to_stderr {
        fmt.with_writer(std::io::stderr)
            .try_init()
            .map_err(|e| anyhow::anyhow!("tracing init: {e}"))?;
    } else {
        fmt.try_init()
            .map_err(|e| anyhow::anyhow!("tracing init: {e}"))?;
    }

    if cli.settings_ui {
        return launch_settings_ui();
    }

    if cli.revise_transcript {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        return runtime.block_on(run_revise_transcript(&cli));
    }

    if cli.anki_export {
        return launch_anki_export();
    }

    if cli.set_api_key {
        return run_set_api_key(&cli);
    }

    if let Some(out_path) = cli.self_test_render.clone() {
        return run_self_test_render(&cli, &out_path);
    }

    if let Some(fixture_path) = cli.self_test_auto_detect.clone() {
        return run_self_test_watch(&cli, &fixture_path);
    }

    if cli.text_mode || cli.translate_once || cli.translate_fixture.is_some() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        return runtime.block_on(run_headless(cli));
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    #[cfg(target_os = "macos")]
    overlay_window::macos_set_accessory_activation_policy();

    let preview_selection = preview_monitor_selection(&cli);

    // A Finder/Dock launch has no TTY on stdin, and gets the settings window
    // opened up-front so double-clicking the app always shows UI. A CLI
    // launch keeps today's overlay-only behavior.
    #[cfg(feature = "settings-ui")]
    if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        overlay_window::open_settings_window();
    }

    let shared = overlay_window::OverlayShared::new();

    // The worker is supervised: a startup failure (typically no API key yet)
    // retries with freshly loaded settings and keyring instead of dying, and
    // a settings.json edit — the settings window is a separate process —
    // restarts it so changes apply without relaunching the app.
    let worker_shared = shared.clone();
    overlay_window::launch_blocking_with_monitor(preview_selection, shared, move |initial_overlay| {
        runtime.block_on(async move {
            let mut first_run = true;
            loop {
                let overlay = initial_overlay.duplicate();
                let attempt =
                    run_worker(cli.clone(), overlay, worker_shared.clone(), first_run).await;
                first_run = false;
                match attempt {
                    Ok(WorkerExit::Shutdown) => break,
                    Ok(WorkerExit::SettingsChanged) => {
                        tracing::info!(
                            target: "kotoba::worker",
                            "settings changed on disk; restarting worker"
                        );
                    }
                    Err(e) => {
                        tracing::error!("worker failed: {e}; retrying in 3s");
                        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    }
                }
            }
        });
    })?;

    Ok(())
}

enum WorkerExit {
    Shutdown,
    SettingsChanged,
}

/// Peek at `cli.monitor` before `run_worker` (and the persisted settings) take
/// over, so the overlay window can be created on the right monitor on first
/// frame. If parsing fails we fall back to Primary; the worker will surface
/// any validation error properly when it applies overrides for real.
fn preview_monitor_selection(cli: &Cli) -> MonitorSelection {
    match cli.monitor.as_deref() {
        Some(raw) => parse_monitor_selection(raw).unwrap_or(MonitorSelection::Primary),
        None => MonitorSelection::Primary,
    }
}

#[cfg(feature = "settings-ui")]
fn launch_settings_ui() -> anyhow::Result<()> {
    let store = Arc::new(FsSettingsStore::at_project_dirs()?);
    let path = store.path().to_path_buf();
    let glossary_store = Arc::new(FsGlossaryStore::at_project_dirs()?);
    let secret_store = Arc::new(KeyringSecretStore::new());

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let exists = runtime.block_on(async { store.load().await.is_ok() });
    if !exists {
        let defaults = default_settings()?;
        runtime.block_on(async { store.save(&defaults).await }).ok();
    }
    drop(runtime);

    kotoba::adapters::settings_ui::run_settings_ui(store, glossary_store, secret_store, Some(path))
        .map_err(|e| anyhow::anyhow!("settings UI: {e}"))?;
    Ok(())
}

#[cfg(not(feature = "settings-ui"))]
fn launch_settings_ui() -> anyhow::Result<()> {
    Err(anyhow::anyhow!(
        "--settings-ui requires the `settings-ui` build feature; rebuild with `cargo build --features settings-ui`"
    ))
}

/// Headless twin of the export UI's revision button, but in place: the
/// transcript file is rewritten with only the lines the model judged to be
/// dialogue. What was dropped is printed so nothing disappears silently.
async fn run_revise_transcript(cli: &Cli) -> anyhow::Result<()> {
    use kotoba::domain::transcript::LineVerdict;
    use kotoba::domain::usecase::revise_transcript::ReviseTranscript;
    use kotoba::ports::dialogue_judge::DialogueJudge;

    let store = FsTranscriptStore::at_project_dirs().map_err(|e| anyhow::anyhow!("{e}"))?;
    let entries = store.load().await.map_err(|e| anyhow::anyhow!("{e}"))?;
    if entries.is_empty() {
        println!("transcript is empty; nothing to revise");
        return Ok(());
    }

    let settings_store = Arc::new(FsSettingsStore::at_project_dirs()?);
    let settings = load_settings(cli, settings_store.as_ref()).await?;
    let kind = settings.provider().kind();
    let env_value = std::env::var(kind.env_var()).ok();
    let secret_store = KeyringSecretStore::new();
    let (api_key, _) =
        resolve_api_key(kind, env_value, &secret_store).map_err(|e| anyhow::anyhow!("{e}"))?;
    let judge: Arc<dyn DialogueJudge> = Arc::new(
        kotoba::adapters::llm::OpenAiCompatJudge::build(settings.provider(), api_key)
            .map_err(|e| anyhow::anyhow!("{e}"))?,
    );

    println!(
        "asking {} about {} transcript line(s)…",
        settings.provider().model().as_str(),
        entries.len()
    );
    let verdicts = ReviseTranscript::new(judge)
        .run(&entries)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;

    let mut kept: Vec<&kotoba::domain::transcript::TranscriptEntry> = Vec::new();
    let mut dropped: Vec<&str> = Vec::new();
    for (entry, verdict) in entries.iter().zip(&verdicts) {
        match verdict {
            LineVerdict::Dialogue => kept.push(entry),
            LineVerdict::Noise => dropped.push(entry.identity()),
        }
    }

    if dropped.is_empty() {
        println!("every line reads as dialogue; transcript unchanged");
        return Ok(());
    }
    store.clear().await.map_err(|e| anyhow::anyhow!("{e}"))?;
    for entry in &kept {
        store.append(entry).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    println!("kept {} dialogue line(s), dropped {}:", kept.len(), dropped.len());
    for line in dropped {
        println!("  - {line}");
    }
    Ok(())
}

#[cfg(feature = "settings-ui")]
fn launch_anki_export() -> anyhow::Result<()> {
    use kotoba::adapters::anki_connect::AnkiConnectExporter;
    use kotoba::adapters::tts_openai::OpenAiSpeechSynthesizer;
    use kotoba::ports::card_exporter::CardExporter;
    use kotoba::ports::dialogue_judge::DialogueJudge;
    use kotoba::ports::speech_synthesizer::SpeechSynthesizer;
    use kotoba::ports::transcript_store::TranscriptStore;

    let store: Arc<dyn TranscriptStore> =
        Arc::new(FsTranscriptStore::at_project_dirs().map_err(|e| anyhow::anyhow!("{e}"))?);

    // Audio always comes from OpenAI regardless of the translation provider;
    // without a key the review still works, cards just export silent.
    let secret_store = KeyringSecretStore::new();
    let env_value = std::env::var(ProviderKind::OpenAi.env_var()).ok();
    let synthesizer: Option<Arc<dyn SpeechSynthesizer>> =
        match resolve_api_key(ProviderKind::OpenAi, env_value, &secret_store) {
            Ok((key, _)) => Some(Arc::new(
                OpenAiSpeechSynthesizer::new(key).map_err(|e| anyhow::anyhow!("{e}"))?,
            )),
            Err(e) => {
                tracing::warn!(target: "kotoba::anki", "{e}; card audio disabled");
                None
            }
        };

    // The AI revision speaks through the translation provider; no key just
    // greys the button out.
    let judge: Option<Arc<dyn DialogueJudge>> = {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let settings_store = FsSettingsStore::at_project_dirs()?;
        let settings = runtime.block_on(async { settings_store.load().await });
        match settings {
            Ok(settings) => {
                let kind = settings.provider().kind();
                let env_value = std::env::var(kind.env_var()).ok();
                match resolve_api_key(kind, env_value, &secret_store) {
                    Ok((key, _)) => {
                        kotoba::adapters::llm::OpenAiCompatJudge::build(settings.provider(), key)
                            .map(|j| Arc::new(j) as Arc<dyn DialogueJudge>)
                            .ok()
                    }
                    Err(e) => {
                        tracing::warn!(target: "kotoba::anki", "{e}; AI revision disabled");
                        None
                    }
                }
            }
            Err(e) => {
                tracing::warn!(target: "kotoba::anki", error = %e, "no settings; AI revision disabled");
                None
            }
        }
    };

    let exporter: Arc<dyn CardExporter> =
        Arc::new(AnkiConnectExporter::new().map_err(|e| anyhow::anyhow!("{e}"))?);

    kotoba::adapters::export_ui::run_export_ui(store, synthesizer, judge, exporter)
        .map_err(|e| anyhow::anyhow!("{e}"))
}

#[cfg(not(feature = "settings-ui"))]
fn launch_anki_export() -> anyhow::Result<()> {
    Err(anyhow::anyhow!(
        "--anki-export requires the `settings-ui` build feature; rebuild with `cargo build --features settings-ui`"
    ))
}

fn run_set_api_key(cli: &Cli) -> anyhow::Result<()> {
    let kind = match cli.provider.as_deref() {
        Some(raw) => parse_provider_kind(raw)?,
        None => ProviderKind::default(),
    };
    eprintln!(
        "Paste the {} API key and press Enter (input is read from stdin):",
        kind.label()
    );
    let mut raw = String::new();
    std::io::stdin().read_line(&mut raw)?;
    let key = ApiKey::new(&raw).map_err(|e| anyhow::anyhow!("invalid key: {e}"))?;
    let store = KeyringSecretStore::new();
    store
        .set(&SecretRef::for_provider(kind), &key)
        .map_err(|e| anyhow::anyhow!("keychain store failed: {e}"))?;
    println!(
        "{} API key stored in the OS keychain (service {}, account {}).",
        kind.label(),
        SecretRef::for_provider(kind).service(),
        SecretRef::for_provider(kind).account()
    );
    Ok(())
}

async fn run_worker(
    cli: Cli,
    initial_overlay: Box<dyn OverlayHidden>,
    shared: overlay_window::OverlayShared,
    first_run: bool,
) -> anyhow::Result<WorkerExit> {
    let watch_active = Arc::clone(&shared.watch_active);
    let store = Arc::new(FsSettingsStore::at_project_dirs()?);
    let mut settings = load_settings(&cli, store.as_ref()).await?;
    store.save(&settings).await.ok();
    let mut settings_mtime = store.modified_at();

    let glossary = load_glossary(&settings).await?;
    let registry: Arc<dyn MonitorRegistry> = Arc::new(XcapMonitorRegistry::new());
    let monitor = resolve_monitor(registry.as_ref(), &settings)?;

    let translator = build_translator(&settings, Some(Arc::clone(&glossary)))?;
    let font_path = cli
        .font
        .clone()
        .unwrap_or_else(|| PathBuf::from(DEFAULT_FONT_MACOS));
    let renderer: Arc<dyn SubtitleRenderer> = Arc::new(BandRenderer::load(&font_path)?);
    let capture: Arc<dyn ScreenCapture> = build_screen_capture(monitor.clone()).await?;
    let probe: Arc<dyn GameContextProbe> = Arc::new(ActiveWinProbe::new());

    let translate_uc = TranslateDialogue::new(Arc::clone(&translator), Arc::clone(&renderer));
    let cycle_speed_uc = CycleSpeed::new(Arc::clone(&store) as Arc<dyn SettingsStore>);

    // Every revealed line lands in the transcript for the post-session Anki
    // review; losing the transcript is not worth losing the overlay over.
    let mut transcript_recorder = match FsTranscriptStore::at_project_dirs() {
        Ok(transcript_store) => Some(RecordTranscript::new(
            Arc::new(transcript_store) as Arc<dyn TranscriptStore>
        )),
        Err(e) => {
            tracing::warn!(target: "kotoba::worker", error = %e, "transcript unavailable; session review disabled");
            None
        }
    };

    let listener: Box<dyn HotkeyListener> = build_hotkey_listener(
        settings.translate_hotkey(),
        settings.toggle_watch_hotkey(),
        settings.dismiss_hotkey(),
        settings.cycle_speed_hotkey(),
    )
    .await?;

    // Watching starts ON: the primary flow needs no hotkey. Only the first
    // worker run applies `watch_on_start` — a settings-triggered restart
    // must not undo a pause the user made from the tray or hotkey.
    if first_run {
        watch_active.store(settings.watch_on_start(), Ordering::Relaxed);
    }
    let (watch_tx, mut watch_rx) = tokio::sync::mpsc::unbounded_channel::<WatchSignal>();
    {
        let active = Arc::clone(&watch_active);
        let capture: Arc<dyn ScreenCapture> = Arc::clone(&capture);
        let ocr: Arc<dyn OnDeviceOcr> = build_on_device_ocr(settings.source_language())?;
        let change_detector: Arc<dyn ChangeDetector> =
            build_change_detector(Arc::clone(&capture), &monitor)?;
        let interval_ms = settings.watch_interval_ms();
        // Settle + report-once are load-bearing: without them an animated
        // scene fires a report per poll and each one aborts the in-flight
        // translation, so the subtitle never appears in-game.
        let watch_config = WatchConfig::default()
            .with_settle_delay(settings.settle_delay_ms(), interval_ms)
            .with_hide_delay(settings.hide_delay_ms(), interval_ms);
        let watch_uc = Watch::new(capture, ocr, change_detector, watch_config);
        tokio::spawn(async move {
            let mut state = WatchState::new();
            let mut tick =
                tokio::time::interval(std::time::Duration::from_millis(interval_ms.max(50)));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                // A worker restart drops the receiver; without this check the
                // orphaned task would keep capturing the screen forever.
                if watch_tx.is_closed() {
                    break;
                }
                if !active.load(Ordering::Relaxed) {
                    state.reset();
                    continue;
                }
                match watch_uc.tick(&mut state).await {
                    Ok(WatchOutcome::NewText { text, screenshot }) => {
                        tracing::info!(
                            target: "kotoba::worker",
                            chars = text.chars().count(),
                            "watch detected new text"
                        );
                        let detected = Detected { screenshot };
                        if watch_tx.send(WatchSignal::NewText(detected)).is_err() {
                            break;
                        }
                    }
                    Ok(WatchOutcome::TextVanished) => {
                        if watch_tx.send(WatchSignal::Vanished).is_err() {
                            break;
                        }
                    }
                    Ok(WatchOutcome::NoChange) | Ok(WatchOutcome::Unchanged) => {}
                    Err(e) => {
                        tracing::warn!(target: "kotoba::worker", error = %e, "watch tick failed");
                    }
                }
            }
        });
    }

    let mut session = OverlaySession::new(initial_overlay);
    // Render the band at the overlay window's real pixel size. The monitor
    // registry reports logical points on macOS (1512 on a Retina display
    // whose window surface is 3024 wide), which would draw the subtitle at
    // half resolution and stretch it.
    let (band_w, band_h) = {
        let mut waited_ms = 0u64;
        loop {
            if let Some(size) = shared.band_size.get() {
                break (size.width, size.height);
            }
            if waited_ms >= 2000 {
                tracing::warn!(
                    target: "kotoba::worker",
                    "overlay window size unavailable; falling back to monitor-reported size"
                );
                break (
                    monitor.width(),
                    ((monitor.height() as f32) * BAND_HEIGHT_RATIO).max(1.0) as u32,
                );
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            waited_ms += 50;
        }
    };
    let mut last_subtitle: Option<Subtitle> = None;

    tracing::info!(
        "kotoba ready. watching={}, translate={}, toggle-watch={}, dismiss={}, cycle-speed={}, lang={}, provider={:?}, model={}",
        watch_active.load(Ordering::Relaxed),
        settings.translate_hotkey(),
        settings.toggle_watch_hotkey(),
        settings.dismiss_hotkey(),
        settings.cycle_speed_hotkey(),
        settings.target_language().as_str(),
        settings.provider().kind(),
        settings.provider().model().as_str(),
    );

    let mut pending: Option<Detected> = None;
    let mut reload_check = tokio::time::interval(std::time::Duration::from_secs(2));
    reload_check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        if let Some(detected) = pending.take() {
            let interrupt = run_translation_job(
                &translate_uc,
                &detected,
                &settings,
                probe.as_ref(),
                band_w,
                band_h,
                &mut session,
                &mut last_subtitle,
                listener.as_ref(),
                &mut watch_rx,
                &watch_active,
                &mut transcript_recorder,
            )
            .await;
            match interrupt {
                JobInterrupt::Finished => {}
                JobInterrupt::Replace(next) => {
                    let latest = drain_to_latest(&mut watch_rx, WatchSignal::NewText(next));
                    pending =
                        handle_watch_signal(latest, &settings, &mut session, &mut last_subtitle)
                            .await;
                }
                JobInterrupt::Hide => {
                    hide_subtitle(&mut session, &mut last_subtitle).await;
                }
                JobInterrupt::TranslateNow => match capture.capture_primary().await {
                    Ok(shot) => pending = Some(Detected::from_capture(shot)),
                    Err(e) => {
                        tracing::error!(target: "kotoba::worker", error = %e, "capture failed")
                    }
                },
                JobInterrupt::Dismiss => {
                    if let Err(e) = session.hide().await {
                        tracing::warn!(target: "kotoba::worker", error = %e, "dismiss error");
                    }
                }
                JobInterrupt::Shutdown => break,
            }
            continue;
        }

        tokio::select! {
            ev = listener.next() => {
                let Some(ev) = ev else { break };
                match ev {
                    HotkeyEvent::TranslateNow => {
                        tracing::info!(target: "kotoba::worker", "translate-now pressed");
                        match capture.capture_primary().await {
                            Ok(shot) => pending = Some(Detected::from_capture(shot)),
                            Err(e) => tracing::error!(target: "kotoba::worker", error = %e, "capture failed"),
                        }
                    }
                    HotkeyEvent::ToggleWatch => {
                        toggle_watch(&watch_active, &settings);
                    }
                    HotkeyEvent::Dismiss => {
                        tracing::info!(target: "kotoba::worker", "dismiss pressed");
                        if let Err(e) = session.hide().await {
                            tracing::warn!(target: "kotoba::worker", error = %e, "dismiss error");
                        }
                    }
                    HotkeyEvent::CycleRevealSpeed => {
                        match cycle_speed_uc.run().await {
                            Ok(new_speed) => {
                                settings = settings.with_reveal_speed(new_speed);
                                settings_mtime = store.modified_at();
                                tracing::info!(target: "kotoba::worker", speed = ?new_speed, "reveal speed cycled");
                                rerender_full(&renderer, &mut session, &last_subtitle, band_w, band_h, settings.show_original()).await;
                            }
                            Err(e) => tracing::error!(target: "kotoba::worker", error = %e, "cycle speed error"),
                        }
                    }
                }
            }
            Some(signal) = watch_rx.recv() => {
                let latest = drain_to_latest(&mut watch_rx, signal);
                pending = handle_watch_signal(latest, &settings, &mut session, &mut last_subtitle).await;
            }
            _ = reload_check.tick() => {
                if store.modified_at() != settings_mtime {
                    hide_subtitle(&mut session, &mut last_subtitle).await;
                    return Ok(WorkerExit::SettingsChanged);
                }
            }
        }
    }

    Ok(WorkerExit::Shutdown)
}

/// A frame worth translating.
struct Detected {
    screenshot: Screenshot,
}

impl Detected {
    fn from_capture(screenshot: Screenshot) -> Self {
        Self { screenshot }
    }
}

enum WatchSignal {
    NewText(Detected),
    Vanished,
}

enum JobInterrupt {
    Finished,
    Replace(Detected),
    Hide,
    TranslateNow,
    Dismiss,
    Shutdown,
}

/// A `NewText` signal becomes the next translation job; `Vanished` hides the
/// subtitle (when auto-hide is on) — the dialogue left the screen.
async fn handle_watch_signal(
    signal: WatchSignal,
    settings: &Settings,
    session: &mut OverlaySession,
    last_subtitle: &mut Option<Subtitle>,
) -> Option<Detected> {
    match signal {
        WatchSignal::NewText(detected) => Some(detected),
        WatchSignal::Vanished => {
            if settings.auto_hide() {
                tracing::info!(target: "kotoba::worker", "dialogue left the screen; hiding subtitle");
                hide_subtitle(session, last_subtitle).await;
            }
            None
        }
    }
}

async fn hide_subtitle(session: &mut OverlaySession, last_subtitle: &mut Option<Subtitle>) {
    *last_subtitle = None;
    if let Err(e) = session.hide().await {
        tracing::warn!(target: "kotoba::worker", error = %e, "auto-hide failed");
    }
}

/// Run one translate-and-reveal job while staying responsive: a newer
/// detection replaces the job mid-reveal (typewriter restarts with the new
/// line), dismiss aborts it, and the watch toggle flips without stopping it.
#[allow(clippy::too_many_arguments)]
async fn run_translation_job(
    translate_uc: &TranslateDialogue,
    detected: &Detected,
    settings: &Settings,
    probe: &dyn GameContextProbe,
    band_w: u32,
    band_h: u32,
    session: &mut OverlaySession,
    last_subtitle: &mut Option<Subtitle>,
    listener: &dyn HotkeyListener,
    watch_rx: &mut tokio::sync::mpsc::UnboundedReceiver<WatchSignal>,
    watch_active: &Arc<AtomicBool>,
    transcript_recorder: &mut Option<RecordTranscript>,
) -> JobInterrupt {
    let game: Option<GameContext> = if settings.game_context_enabled() {
        probe.current().ok().flatten()
    } else {
        None
    };
    let view = RevealView {
        viewport_w: band_w,
        viewport_h: band_h,
        speed: settings.reveal_speed(),
        show_original: settings.show_original(),
        auto_hide: settings.auto_hide(),
    };

    let langs = settings.target_languages();
    let job = translate_uc.run(
        &detected.screenshot,
        &langs,
        game.as_ref(),
        view,
        session,
        last_subtitle.clone(),
    );
    tokio::pin!(job);

    loop {
        tokio::select! {
            result = &mut job => {
                match result {
                    Ok(Some(subtitle)) => {
                        tracing::info!(
                            target: "kotoba::worker",
                            chars = subtitle.dialogue().as_str().chars().count(),
                            "subtitle revealed"
                        );
                        if let Some(recorder) = transcript_recorder.as_mut()
                            && let Err(e) = recorder
                                .record(settings.source_language(), &subtitle)
                                .await
                        {
                            tracing::warn!(target: "kotoba::worker", error = %e, "transcript record failed");
                        }
                        *last_subtitle = Some(subtitle);
                    }
                    Ok(None) => {
                        tracing::info!(target: "kotoba::worker", "no dialogue on screen");
                    }
                    Err(e) => {
                        tracing::error!(target: "kotoba::worker", error = %e, "translation failed");
                    }
                }
                return JobInterrupt::Finished;
            }
            Some(signal) = watch_rx.recv() => {
                match signal {
                    WatchSignal::NewText(next) => {
                        tracing::info!(target: "kotoba::worker", "newer text detected; replacing current subtitle");
                        return JobInterrupt::Replace(next);
                    }
                    WatchSignal::Vanished => {
                        if settings.auto_hide() {
                            tracing::info!(target: "kotoba::worker", "dialogue left the screen mid-reveal; hiding");
                            return JobInterrupt::Hide;
                        }
                    }
                }
            }
            ev = listener.next() => {
                match ev {
                    None => return JobInterrupt::Shutdown,
                    Some(HotkeyEvent::TranslateNow) => return JobInterrupt::TranslateNow,
                    Some(HotkeyEvent::Dismiss) => return JobInterrupt::Dismiss,
                    Some(HotkeyEvent::ToggleWatch) => {
                        toggle_watch(watch_active, settings);
                    }
                    Some(HotkeyEvent::CycleRevealSpeed) => {
                        tracing::info!(
                            target: "kotoba::worker",
                            "reveal speed cycle deferred until the current line finishes"
                        );
                    }
                }
            }
        }
    }
}

fn toggle_watch(watch_active: &Arc<AtomicBool>, settings: &Settings) {
    let was = watch_active.fetch_xor(true, Ordering::Relaxed);
    if was {
        tracing::info!(target: "kotoba::worker", "watching OFF");
    } else {
        tracing::info!(
            target: "kotoba::worker",
            interval_ms = settings.watch_interval_ms(),
            "watching ON"
        );
    }
}

fn drain_to_latest(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<WatchSignal>,
    newest: WatchSignal,
) -> WatchSignal {
    let mut latest = newest;
    while let Ok(signal) = rx.try_recv() {
        latest = signal;
    }
    latest
}

async fn rerender_full(
    renderer: &Arc<dyn SubtitleRenderer>,
    session: &mut OverlaySession,
    last_subtitle: &Option<Subtitle>,
    band_w: u32,
    band_h: u32,
    show_original: bool,
) {
    if !session.is_visible() {
        return;
    }
    let Some(subtitle) = last_subtitle else {
        return;
    };
    let full = RevealProgress::new(subtitle.dialogue().as_str().chars().count());
    match renderer.render(band_w, band_h, subtitle, full, show_original) {
        Ok(frame) => {
            if let Err(e) = session.show_or_update(frame).await {
                tracing::warn!(target: "kotoba::worker", error = %e, "rerender show failed");
            }
        }
        Err(e) => tracing::warn!(target: "kotoba::worker", error = %e, "rerender failed"),
    }
}

async fn load_settings(cli: &Cli, store: &FsSettingsStore) -> anyhow::Result<Settings> {
    match store.load().await {
        Ok(s) => apply_cli_overrides(s, cli),
        Err(e) => {
            tracing::info!("no persisted settings ({e}); using defaults");
            apply_cli_overrides(default_settings()?, cli)
        }
    }
}

async fn load_glossary(
    settings: &Settings,
) -> anyhow::Result<Arc<parking_lot::RwLock<Glossary>>> {
    let glossary_store: Arc<dyn GlossaryStore> = match settings.glossary_path() {
        Some(p) => Arc::new(FsGlossaryStore::at_path(p.to_path_buf())),
        None => Arc::new(FsGlossaryStore::at_project_dirs()?),
    };
    let initial = if settings.glossary_enabled() {
        match glossary_store.load().await {
            Ok(g) => g,
            Err(e) => {
                tracing::warn!(
                    target: "kotoba::worker",
                    error = %e,
                    "glossary load failed; starting with empty glossary"
                );
                Glossary::default()
            }
        }
    } else {
        Glossary::default()
    };
    Ok(Arc::new(parking_lot::RwLock::new(initial)))
}

fn resolve_monitor(
    registry: &dyn MonitorRegistry,
    settings: &Settings,
) -> anyhow::Result<MonitorInfo> {
    match registry.resolve(settings.monitor()) {
        Ok(m) => Ok(m),
        Err(e) => {
            tracing::warn!(
                target: "kotoba::worker",
                error = %e,
                selection = ?settings.monitor(),
                "monitor selection not resolvable; falling back to Primary"
            );
            registry
                .resolve(&MonitorSelection::Primary)
                .map_err(|e| anyhow::anyhow!("primary monitor resolution failed: {e}"))
        }
    }
}

fn build_translator(
    settings: &Settings,
    glossary: Option<Arc<parking_lot::RwLock<Glossary>>>,
) -> anyhow::Result<Arc<dyn DialogueTranslator>> {
    let kind = settings.provider().kind();
    let env_value = std::env::var(kind.env_var()).ok();
    let secret_store = KeyringSecretStore::new();
    let (api_key, source) = resolve_api_key(kind, env_value, &secret_store)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    tracing::info!(
        target: "kotoba::worker",
        provider = kind.label(),
        source = %source.describe(kind),
        "API key resolved"
    );
    let glossary = if settings.glossary_enabled() {
        glossary
    } else {
        None
    };
    let translator = llm::build(settings.provider(), api_key, glossary)?;
    Ok(translator)
}

fn apply_cli_overrides(settings: Settings, cli: &Cli) -> anyhow::Result<Settings> {
    let mut s = settings;
    if let Some(raw) = cli.provider.as_deref() {
        let kind = parse_provider_kind(raw)?;
        if s.provider().kind() != kind {
            s = s.with_provider(ProviderConfig::default_for(kind));
        }
    }
    if let Some(raw) = cli.base_url.as_deref() {
        let provider = s.provider().clone().with_base_url(BaseUrl::new(raw)?);
        s = s.with_provider(provider);
    }
    if let Some(raw) = cli.model.as_deref() {
        let provider = s.provider().clone().with_model(ModelName::new(raw)?);
        s = s.with_provider(provider);
    }
    if let Some(raw) = cli.language.as_deref() {
        let targets = TargetLanguages::parse(raw)?;
        s = s.with_target_languages(
            targets.primary().clone(),
            targets.additional().to_vec(),
        );
    }
    if let Some(lang) = cli.source_language.as_deref() {
        s = s.with_source_language(LanguageCode::new(lang)?);
    }
    if let Some(raw) = cli.reveal_speed.as_deref() {
        s = s.with_reveal_speed(parse_reveal_speed(raw)?);
    }
    if let Some(show) = cli.show_original {
        s = s.with_show_original(show);
    }
    if let Some(watch) = cli.watch_on_start {
        s = s.with_watch_on_start(watch);
    }
    if let Some(ms) = cli.watch_interval_ms {
        s = s.with_watch_interval_ms(ms);
    }
    if let Some(ms) = cli.hide_delay_ms {
        s = s.with_hide_delay_ms(ms);
    }
    if let Some(ms) = cli.settle_delay_ms {
        s = s.with_settle_delay_ms(ms);
    }
    if let Some(auto_hide) = cli.auto_hide {
        s = s.with_auto_hide(auto_hide);
    }
    if let Some(enabled) = cli.game_context {
        s = s.with_game_context_enabled(enabled);
    }
    if let Some(t) = cli.translate_hotkey.as_deref() {
        s = s.with_translate_hotkey(HotkeyCombo::parse(t)?);
    }
    if let Some(w) = cli.toggle_watch_hotkey.as_deref() {
        s = s.with_toggle_watch_hotkey(HotkeyCombo::parse(w)?);
    }
    if let Some(d) = cli.dismiss_hotkey.as_deref() {
        s = s.with_dismiss_hotkey(HotkeyCombo::parse(d)?);
    }
    if let Some(c) = cli.cycle_speed_hotkey.as_deref() {
        s = s.with_cycle_speed_hotkey(HotkeyCombo::parse(c)?);
    }
    if let Some(enabled) = cli.glossary_enabled {
        s = s.with_glossary_enabled(enabled);
    }
    if let Some(path) = cli.glossary_path.clone() {
        s = s.with_glossary_path(Some(path));
    }
    if let Some(raw) = cli.monitor.as_deref() {
        s = s.with_monitor(parse_monitor_selection(raw)?);
    }
    Ok(s)
}

fn parse_provider_kind(raw: &str) -> anyhow::Result<ProviderKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "openai" => Ok(ProviderKind::OpenAi),
        "openrouter" => Ok(ProviderKind::OpenRouter),
        other => Err(anyhow::anyhow!(
            "invalid --provider {other:?}: expected openai or openrouter"
        )),
    }
}

fn parse_reveal_speed(raw: &str) -> anyhow::Result<TypewriterSpeed> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "slow" => Ok(TypewriterSpeed::Slow),
        "normal" => Ok(TypewriterSpeed::Normal),
        "fast" => Ok(TypewriterSpeed::Fast),
        "immediate" => Ok(TypewriterSpeed::Immediate),
        other => Err(anyhow::anyhow!(
            "invalid --reveal-speed {other:?}: expected slow, normal, fast, or immediate"
        )),
    }
}

fn parse_monitor_selection(raw: &str) -> anyhow::Result<MonitorSelection> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("primary") {
        return Ok(MonitorSelection::Primary);
    }
    if let Ok(idx) = trimmed.parse::<u32>() {
        return Ok(MonitorSelection::ByIndex(idx));
    }
    MonitorSelection::by_name(trimmed)
        .map_err(|e| anyhow::anyhow!("invalid --monitor {raw:?}: {e}"))
}

fn build_on_device_ocr(source: &LanguageCode) -> anyhow::Result<Arc<dyn OnDeviceOcr>> {
    #[cfg(target_os = "macos")]
    {
        Ok(Arc::new(kotoba::adapters::ocr::AppleVisionOcr::new(source)))
    }
    #[cfg(target_os = "windows")]
    {
        Ok(Arc::new(kotoba::adapters::ocr::WinRtOcr::new(source)))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let paddle = kotoba::adapters::ocr::PaddleOnnxOcr::new(source, None)
            .map_err(|e| anyhow::anyhow!("paddle init: {e}"))?;
        Ok(Arc::new(paddle))
    }
}

fn build_change_detector(
    capture: Arc<dyn ScreenCapture>,
    monitor: &MonitorInfo,
) -> anyhow::Result<Arc<dyn ChangeDetector>> {
    #[cfg(target_os = "windows")]
    {
        let monitor_index = monitor.id();
        match DxgiChangeDetector::new(monitor_index) {
            Ok(d) => Ok(Arc::new(d)),
            Err(e) => {
                tracing::warn!(
                    target: "kotoba::worker",
                    error = %e,
                    requested_index = monitor_index,
                    "DXGI duplication unavailable; falling back to hash-based change detector"
                );
                let hasher: Arc<dyn PerceptualHasher> = Arc::new(LumaGridHasher::new());
                Ok(Arc::new(HashChangeDetector::new(
                    capture,
                    hasher,
                    HashChangeConfig::lunatranslator_defaults(),
                )))
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = monitor;
        let hasher: Arc<dyn PerceptualHasher> = Arc::new(LumaGridHasher::new());
        Ok(Arc::new(HashChangeDetector::new(
            capture,
            hasher,
            HashChangeConfig::lunatranslator_defaults(),
        )))
    }
}

async fn build_hotkey_listener(
    translate: &HotkeyCombo,
    toggle_watch: &HotkeyCombo,
    dismiss: &HotkeyCombo,
    cycle_speed: &HotkeyCombo,
) -> anyhow::Result<Box<dyn HotkeyListener>> {
    #[cfg(all(target_os = "linux", feature = "wayland"))]
    {
        use kotoba::adapters::linux_session::{LinuxSessionKind, detect_session_kind};
        match detect_session_kind() {
            LinuxSessionKind::Wayland => {
                tracing::info!(target: "kotoba::main", "linux wayland session detected; using portal hotkeys");
                let l = kotoba::adapters::hotkey_wayland::WaylandHotkeyListener::new(
                    translate,
                    toggle_watch,
                    dismiss,
                    cycle_speed,
                )
                .await?;
                return Ok(Box::new(l));
            }
            LinuxSessionKind::X11 | LinuxSessionKind::Unknown => {
                tracing::info!(
                    target: "kotoba::main",
                    "linux non-wayland session; using global-hotkey adapter"
                );
            }
        }
    }
    let l = GlobalHotkeyListener::new(translate, toggle_watch, dismiss, cycle_speed)?;
    Ok(Box::new(l))
}

async fn build_screen_capture(monitor: MonitorInfo) -> anyhow::Result<Arc<dyn ScreenCapture>> {
    #[cfg(all(target_os = "linux", feature = "wayland"))]
    {
        use kotoba::adapters::linux_session::{LinuxSessionKind, detect_session_kind};
        match detect_session_kind() {
            LinuxSessionKind::Wayland => {
                tracing::info!(
                    target: "kotoba::main",
                    monitor_name = monitor.name().as_str(),
                    "linux wayland session detected; using portal screencast"
                );
                let store =
                    kotoba::adapters::capture_wayland::RestoreTokenStore::at_project_dirs()?;
                let c = kotoba::adapters::capture_wayland::WaylandScreenCapture::new(store).await?;
                return Ok(Arc::new(c));
            }
            LinuxSessionKind::X11 | LinuxSessionKind::Unknown => {
                tracing::info!(
                    target: "kotoba::main",
                    "linux non-wayland session; using xcap adapter"
                );
            }
        }
    }
    Ok(Arc::new(XcapScreenCapture::new(monitor)))
}

const SELF_TEST_TICKS: usize = 3;

fn run_self_test_watch(cli: &Cli, fixture_path: &std::path::Path) -> anyhow::Result<()> {
    let fixture = FixtureFrame::from_path(fixture_path)
        .map_err(|e| anyhow::anyhow!("load fixture {}: {e}", fixture_path.display()))?;
    let blank = build_blank_baseline(fixture.width(), fixture.height())?;

    let frames = vec![blank.clone(), blank, fixture];
    let capture: Arc<dyn ScreenCapture> = Arc::new(
        FixtureScreenCapture::new(frames).map_err(|e| anyhow::anyhow!("fixture capture: {e}"))?,
    );

    let source_lang = match cli.source_language.as_deref() {
        Some(raw) => LanguageCode::new(raw)?,
        None => LanguageCode::japanese(),
    };

    let ocr = build_on_device_ocr(&source_lang)?;
    let hasher: Arc<dyn PerceptualHasher> = Arc::new(LumaGridHasher::new());
    let change_detector: Arc<dyn ChangeDetector> = Arc::new(HashChangeDetector::new(
        Arc::clone(&capture),
        hasher,
        HashChangeConfig::lunatranslator_defaults(),
    ));
    let watch_uc = Watch::new(capture, ocr, change_detector, WatchConfig::default());

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    let saw_new_text = runtime.block_on(async move {
        let mut state = WatchState::new();
        let mut saw_new_text = false;
        for tick in 1..=SELF_TEST_TICKS {
            let outcome = watch_uc.tick(&mut state).await;
            let payload = serialize_watch_outcome(tick, outcome.as_ref());
            println!("{payload}");
            if let Ok(WatchOutcome::NewText { .. }) = &outcome {
                saw_new_text = true;
            }
            if let Err(e) = &outcome {
                tracing::warn!(target: "kotoba::self_test", error = %e, "watch tick errored");
            }
        }
        saw_new_text
    });

    if saw_new_text {
        Ok(())
    } else {
        std::process::exit(1);
    }
}

fn serialize_watch_outcome(
    tick: usize,
    outcome: Result<&WatchOutcome, &kotoba::domain::usecase::watch::WatchError>,
) -> String {
    let value = match outcome {
        Ok(WatchOutcome::NoChange) => serde_json::json!({
            "tick": tick,
            "outcome": "NoChange",
        }),
        Ok(WatchOutcome::Unchanged) => serde_json::json!({
            "tick": tick,
            "outcome": "Unchanged",
        }),
        Ok(WatchOutcome::NewText { text, screenshot: _ }) => serde_json::json!({
            "tick": tick,
            "outcome": "NewText",
            "text": text,
        }),
        Ok(WatchOutcome::TextVanished) => serde_json::json!({
            "tick": tick,
            "outcome": "TextVanished",
        }),
        Err(e) => serde_json::json!({
            "tick": tick,
            "outcome": "Error",
            "error": format!("{e}"),
        }),
    };
    value.to_string()
}

fn build_blank_baseline(width: u32, height: u32) -> anyhow::Result<FixtureFrame> {
    use image::{ImageBuffer, ImageFormat, Rgb};
    let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_pixel(width, height, Rgb([0, 0, 0]));
    let mut bytes: Vec<u8> = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Png)
        .map_err(|e| anyhow::anyhow!("encode blank baseline: {e}"))?;
    FixtureFrame::new(bytes).map_err(|e| anyhow::anyhow!("build blank baseline: {e}"))
}

fn run_self_test_render(cli: &Cli, out_path: &std::path::Path) -> anyhow::Result<()> {
    use kotoba::domain::subtitle::{
        DialogueText, OriginalText, SpeakerName, TranslatedLine, Translations,
    };

    let font_path = cli
        .font
        .clone()
        .unwrap_or_else(|| PathBuf::from(DEFAULT_FONT_MACOS));
    let renderer = BandRenderer::load(&font_path)?;

    // `--language en,ru` renders one canned line per configured language, so
    // the multi-language band is checkable without a key or a screen.
    let targets = match cli.language.as_deref() {
        Some(raw) => TargetLanguages::parse(raw)?,
        None => TargetLanguages::parse("en")?,
    };
    let canned = |code: &str| -> &'static str {
        match code {
            "ja" => "そのような甘えが、実戦では通用しないことを重々承知でしょう。",
            "ru" => "Тебе стоит понимать, что подобная наивность не поможет в настоящем бою.",
            "pt" | "pt-br" => {
                "Você devia saber que tamanha ingenuidade não ajuda numa batalha de verdade."
            }
            "es" => "Deberías saber que tanta ingenuidad no sirve en una batalla real.",
            _ => "You should be aware that being that naive does not pay off in actual battle.",
        }
    };
    let canned_speaker = |code: &str| -> &'static str {
        match code {
            "ru" => "Клэр",
            "ja" => "クレア",
            _ => "Claire",
        }
    };
    let mut lines = Vec::new();
    for code in std::iter::once(targets.primary()).chain(targets.additional()) {
        lines.push(
            TranslatedLine::new(
                code.clone(),
                DialogueText::new(canned(code.as_str()))
                    .map_err(|e| anyhow::anyhow!("canned dialogue: {e}"))?,
            )
            .with_speaker(SpeakerName::new(canned_speaker(code.as_str())).ok()),
        );
    }
    let translations =
        Translations::new(lines).map_err(|e| anyhow::anyhow!("canned translations: {e}"))?;
    let subtitle = Subtitle::builder()
        .translations(translations)
        .original(
            OriginalText::new(
                "そのような甘えが、実戦では通用しないことをユウナさんも重々承知でしょう。",
            )
            .map_err(|e| anyhow::anyhow!("canned original: {e}"))?,
        )
        .build();

    let full = subtitle.dialogue().as_str().chars().count();
    let revealed = RevealProgress::new(cli.at_reveal.unwrap_or(full).min(full));
    let show_original = cli.show_original.unwrap_or(false);

    let frame = renderer.render(1920, 378, &subtitle, revealed, show_original)?;
    let img = image::RgbaImage::from_raw(frame.width(), frame.height(), frame.rgba().to_vec())
        .ok_or_else(|| anyhow::anyhow!("frame buffer size mismatch"))?;
    img.save(out_path)
        .map_err(|e| anyhow::anyhow!("save {}: {e}", out_path.display()))?;
    println!("{}", out_path.display());
    Ok(())
}

async fn run_headless(cli: Cli) -> anyhow::Result<()> {
    let store = Arc::new(FsSettingsStore::at_project_dirs()?);
    let settings = load_settings(&cli, store.as_ref()).await?;
    let glossary = load_glossary(&settings).await?;
    let translator = build_translator(&settings, Some(glossary))?;

    let game: Option<GameContext> = if settings.game_context_enabled() {
        ActiveWinProbe::new().current().ok().flatten()
    } else {
        None
    };

    if let Some(fixture_path) = cli.translate_fixture.clone() {
        let fixture = FixtureFrame::from_path(&fixture_path)
            .map_err(|e| anyhow::anyhow!("load fixture {}: {e}", fixture_path.display()))?;
        let capture =
            FixtureScreenCapture::new(vec![fixture]).map_err(|e| anyhow::anyhow!("{e}"))?;
        let shot = capture
            .capture_primary()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        return translate_and_print(translator.as_ref(), &shot, &settings, game.as_ref()).await;
    }

    let registry: Arc<dyn MonitorRegistry> = Arc::new(XcapMonitorRegistry::new());
    let monitor = resolve_monitor(registry.as_ref(), &settings)?;
    let capture = build_screen_capture(monitor).await?;

    if cli.translate_once {
        let shot = capture
            .capture_primary()
            .await
            .map_err(|e| anyhow::anyhow!("capture: {e}"))?;
        return translate_and_print(translator.as_ref(), &shot, &settings, game.as_ref()).await;
    }

    run_text_mode_interactive(translator.as_ref(), capture.as_ref(), &settings).await
}

async fn translate_and_print(
    translator: &dyn DialogueTranslator,
    shot: &Screenshot,
    settings: &Settings,
    game: Option<&GameContext>,
) -> anyhow::Result<()> {
    match translator
        .translate(shot.png_bytes(), &settings.target_languages(), game, None)
        .await
    {
        Ok(t) => {
            println!("{}", dialogue_to_json(&t));
            Ok(())
        }
        Err(e) => {
            tracing::error!(target: "kotoba::headless", error = %e, "translation failed");
            std::process::exit(1);
        }
    }
}

async fn run_text_mode_interactive(
    translator: &dyn DialogueTranslator,
    capture: &dyn ScreenCapture,
    settings: &Settings,
) -> anyhow::Result<()> {
    use tokio::io::{AsyncBufReadExt, BufReader};

    println!(
        "kotoba text mode · target {} · press Enter to translate the current screen, type q + Enter to quit",
        settings.target_language().as_str()
    );
    let mut reader = BufReader::new(tokio::io::stdin()).lines();
    loop {
        let line = match reader.next_line().await {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(e) => {
                tracing::error!(target: "kotoba::text_mode", error = %e, "stdin read failed");
                break;
            }
        };
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("q") || trimmed.eq_ignore_ascii_case("quit") {
            break;
        }
        let shot = match capture.capture_primary().await {
            Ok(s) => s,
            Err(e) => {
                tracing::error!(target: "kotoba::text_mode", error = %e, "capture failed");
                continue;
            }
        };
        match translator
            .translate(shot.png_bytes(), &settings.target_languages(), None, None)
            .await
        {
            Ok(t) => print_dialogue_lines(&t),
            Err(e) => {
                tracing::error!(target: "kotoba::text_mode", error = %e, "translation failed")
            }
        }
    }
    Ok(())
}

fn print_dialogue_lines(t: &DialogueTranslation) {
    match t.subtitle() {
        None => println!("(no dialogue on screen)"),
        Some(subtitle) => {
            if let Some(speaker) = subtitle.speaker() {
                println!("speaker : {}", speaker.as_str());
            }
            if let Some(original) = subtitle.original() {
                println!("original: {}", original.as_str());
            }
            println!("dialogue: {}", subtitle.dialogue().as_str());
        }
    }
}

fn dialogue_to_json(t: &DialogueTranslation) -> String {
    let value = match t.subtitle() {
        None => serde_json::json!({
            "has_dialogue": false,
            "detected_source_lang": t.detected_source_lang().map(LanguageCode::as_str),
        }),
        Some(subtitle) => serde_json::json!({
            "has_dialogue": true,
            "detected_source_lang": t.detected_source_lang().map(LanguageCode::as_str),
            "speaker": subtitle.speaker().map(|s| s.as_str()),
            "original": subtitle.original().map(|o| o.as_str()),
            "dialogue": subtitle.dialogue().as_str(),
        }),
    };
    value.to_string()
}

fn default_settings() -> anyhow::Result<Settings> {
    let mac = cfg!(target_os = "macos");
    let modifier = if mac { "Cmd" } else { "Ctrl" };
    Ok(Settings::builder()
        .translate_hotkey(HotkeyCombo::parse(&format!("{modifier}+Shift+T"))?)
        .toggle_watch_hotkey(HotkeyCombo::parse(&format!("{modifier}+Shift+W"))?)
        .dismiss_hotkey(HotkeyCombo::parse(&format!("{modifier}+Shift+D"))?)
        .cycle_speed_hotkey(HotkeyCombo::parse(&format!("{modifier}+Shift+S"))?)
        .target_language(LanguageCode::english())
        .provider(ProviderConfig::default_for(ProviderKind::OpenAi))
        .build())
}
