#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use kotoba::adapters::settings_fs::FsSettingsStore;
use kotoba::domain::hotkey::HotkeyCombo;
use kotoba::domain::language::LanguageCode;
use kotoba::domain::monitor::MonitorSelection;
use kotoba::domain::provider::{BaseUrl, ProviderConfig, ProviderKind};
use kotoba::domain::settings::{ModelName, Settings};
use kotoba::domain::typewriter::TypewriterSpeed;
use kotoba::ports::settings_store::SettingsStore;

fn fixture() -> Settings {
    Settings::builder()
        .translate_hotkey(HotkeyCombo::parse("Cmd+Shift+T").unwrap())
        .toggle_watch_hotkey(HotkeyCombo::parse("Cmd+Shift+W").unwrap())
        .dismiss_hotkey(HotkeyCombo::parse("Cmd+Shift+D").unwrap())
        .cycle_speed_hotkey(HotkeyCombo::parse("Cmd+Shift+S").unwrap())
        .target_language(LanguageCode::new("pt-BR").unwrap())
        .provider(
            ProviderConfig::builder()
                .kind(ProviderKind::OpenRouter)
                .base_url(BaseUrl::new("https://proxy.local/v1").unwrap())
                .model(ModelName::new("anthropic/claude-sonnet-4-6").unwrap())
                .build(),
        )
        .reveal_speed(TypewriterSpeed::Fast)
        .show_original(false)
        .watch_on_start(false)
        .auto_hide(false)
        .watch_interval_ms(750)
        .game_context_enabled(false)
        .monitor(MonitorSelection::ByIndex(1))
        .build()
}

#[tokio::test]
async fn settings_survive_a_save_load_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsSettingsStore::at_path(dir.path().join("settings.json"));

    let original = fixture();
    store.save(&original).await.unwrap();
    let loaded = store.load().await.unwrap();

    assert_eq!(loaded, original);
}

#[tokio::test]
async fn missing_fields_fall_back_to_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    tokio::fs::write(&path, b"{}").await.unwrap();

    let store = FsSettingsStore::at_path(path);
    let loaded = store.load().await.unwrap();

    assert_eq!(loaded.target_language().as_str(), "en");
    assert!(loaded.additional_languages().is_empty());
    assert_eq!(loaded.source_language().as_str(), "ja");
    assert_eq!(loaded.provider().kind(), ProviderKind::OpenAi);
    assert_eq!(loaded.provider().model().as_str(), "gpt-4.1-mini");
    assert_eq!(loaded.reveal_speed(), TypewriterSpeed::Normal);
    // Off by default: the source text is already on screen behind the band.
    assert!(!loaded.show_original());
    assert!(loaded.watch_on_start());
    assert!(loaded.auto_hide());
    assert_eq!(loaded.watch_interval_ms(), 500);
    assert!(loaded.game_context_enabled());
    assert_eq!(loaded.monitor(), &MonitorSelection::Primary);
}

#[tokio::test]
async fn additional_languages_survive_a_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsSettingsStore::at_path(dir.path().join("settings.json"));

    let original = fixture().with_target_languages(
        LanguageCode::new("en").unwrap(),
        vec![
            LanguageCode::new("ru").unwrap(),
            LanguageCode::new("pt").unwrap(),
        ],
    );
    store.save(&original).await.unwrap();
    let loaded = store.load().await.unwrap();

    assert_eq!(loaded, original);
    assert_eq!(loaded.target_languages().len(), 3);
}

/// Config files written before multi-language support have no
/// `additional_languages` key; they must keep loading as single-language.
#[tokio::test]
async fn a_legacy_single_language_file_still_loads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    tokio::fs::write(&path, br#"{"target_language":"pt"}"#)
        .await
        .unwrap();

    let store = FsSettingsStore::at_path(path);
    let loaded = store.load().await.unwrap();

    assert_eq!(loaded.target_language().as_str(), "pt");
    assert!(loaded.additional_languages().is_empty());
    assert_eq!(loaded.target_languages().len(), 1);
}

#[tokio::test]
async fn load_of_missing_file_is_an_io_error() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsSettingsStore::at_path(dir.path().join("nope.json"));
    assert!(store.load().await.is_err());
}
