use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::domain::hotkey::HotkeyCombo;
use crate::domain::language::LanguageCode;
use crate::domain::monitor::{MonitorName, MonitorSelection};
use crate::domain::provider::{BaseUrl, ProviderConfig, ProviderKind};
use crate::domain::settings::{ModelName, Settings};
use crate::domain::typewriter::TypewriterSpeed;
use crate::ports::settings_store::{SettingsError, SettingsStore};

pub struct FsSettingsStore {
    path: PathBuf,
}

impl FsSettingsStore {
    pub fn at_path(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn at_project_dirs() -> Result<Self, SettingsError> {
        let dirs = directories::ProjectDirs::from("dev", "user", "kotoba")
            .ok_or(SettingsError::NoConfigDir)?;
        Ok(Self {
            path: dirs.config_dir().join("settings.json"),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Last write time of the settings file, used to notice edits made by
    /// the settings window (a separate process) so they can apply live.
    pub fn modified_at(&self) -> Option<std::time::SystemTime> {
        std::fs::metadata(&self.path)
            .and_then(|m| m.modified())
            .ok()
    }
}

#[async_trait]
impl SettingsStore for FsSettingsStore {
    async fn load(&self) -> Result<Settings, SettingsError> {
        let bytes = tokio::fs::read(&self.path)
            .await
            .map_err(|e| SettingsError::Io(format!("read {}: {e}", self.path.display())))?;
        let json: SettingsJson =
            serde_json::from_slice(&bytes).map_err(|e| SettingsError::Decode(format!("{e}")))?;
        json.into_domain()
    }

    async fn save(&self, settings: &Settings) -> Result<(), SettingsError> {
        if let Some(parent) = self.path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| SettingsError::Io(format!("mkdir {}: {e}", parent.display())))?;
        }
        let bytes = serde_json::to_vec_pretty(&SettingsJson::from_domain(settings))
            .map_err(|e| SettingsError::Decode(format!("encode: {e}")))?;
        tokio::fs::write(&self.path, bytes)
            .await
            .map_err(|e| SettingsError::Io(format!("write {}: {e}", self.path.display())))?;
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct SettingsJson {
    #[serde(default = "default_translate_hotkey")]
    translate_hotkey: String,
    #[serde(default = "default_toggle_watch_hotkey")]
    toggle_watch_hotkey: String,
    #[serde(default = "default_dismiss_hotkey")]
    dismiss_hotkey: String,
    #[serde(default = "default_cycle_speed_hotkey")]
    cycle_speed_hotkey: String,
    #[serde(default = "default_target_language")]
    target_language: String,
    /// Extra languages stacked under the primary one. Absent in files written
    /// before multi-language support, which is exactly the old behaviour.
    #[serde(default)]
    additional_languages: Vec<String>,
    #[serde(default = "default_source_language")]
    source_language: String,
    #[serde(default)]
    provider: ProviderKind,
    #[serde(default)]
    base_url: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    reveal_speed: TypewriterSpeed,
    #[serde(default)]
    show_original: bool,
    #[serde(default = "default_true")]
    watch_on_start: bool,
    #[serde(default = "default_true")]
    auto_hide: bool,
    #[serde(default = "default_watch_interval_ms")]
    watch_interval_ms: u64,
    #[serde(default = "default_hide_delay_ms")]
    hide_delay_ms: u64,
    #[serde(default = "default_settle_delay_ms")]
    settle_delay_ms: u64,
    #[serde(default = "default_true")]
    game_context_enabled: bool,
    #[serde(default = "default_true")]
    glossary_enabled: bool,
    #[serde(default)]
    glossary_path: Option<PathBuf>,
    #[serde(default)]
    monitor: MonitorSelectionJson,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum MonitorSelectionJson {
    #[default]
    Primary,
    ByIndex {
        index: u32,
    },
    ByName {
        name: String,
    },
}

impl MonitorSelectionJson {
    fn from_domain(s: &MonitorSelection) -> Self {
        match s {
            MonitorSelection::Primary => Self::Primary,
            MonitorSelection::ByIndex(idx) => Self::ByIndex { index: *idx },
            MonitorSelection::ByName(name) => Self::ByName {
                name: name.as_str().to_owned(),
            },
        }
    }

    fn into_domain(self) -> Result<MonitorSelection, SettingsError> {
        match self {
            Self::Primary => Ok(MonitorSelection::Primary),
            Self::ByIndex { index } => Ok(MonitorSelection::ByIndex(index)),
            Self::ByName { name } => MonitorName::new(&name)
                .map(MonitorSelection::ByName)
                .map_err(SettingsError::from),
        }
    }
}

fn modifier() -> &'static str {
    if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" }
}

fn default_translate_hotkey() -> String {
    format!("{}+Shift+T", modifier())
}

fn default_toggle_watch_hotkey() -> String {
    format!("{}+Shift+W", modifier())
}

fn default_dismiss_hotkey() -> String {
    format!("{}+Shift+D", modifier())
}

fn default_cycle_speed_hotkey() -> String {
    format!("{}+Shift+S", modifier())
}

fn default_target_language() -> String {
    "en".to_owned()
}

fn default_source_language() -> String {
    "ja".to_owned()
}

fn default_true() -> bool {
    true
}

fn default_hide_delay_ms() -> u64 {
    2000
}

fn default_settle_delay_ms() -> u64 {
    500
}

fn default_watch_interval_ms() -> u64 {
    500
}

impl SettingsJson {
    fn from_domain(s: &Settings) -> Self {
        Self {
            translate_hotkey: s.translate_hotkey().to_string(),
            toggle_watch_hotkey: s.toggle_watch_hotkey().to_string(),
            dismiss_hotkey: s.dismiss_hotkey().to_string(),
            cycle_speed_hotkey: s.cycle_speed_hotkey().to_string(),
            target_language: s.target_language().as_str().to_owned(),
            additional_languages: s
                .additional_languages()
                .iter()
                .map(|l| l.as_str().to_owned())
                .collect(),
            source_language: s.source_language().as_str().to_owned(),
            provider: s.provider().kind(),
            base_url: Some(s.provider().base_url().as_str().to_owned()),
            model: Some(s.provider().model().as_str().to_owned()),
            reveal_speed: s.reveal_speed(),
            show_original: s.show_original(),
            watch_on_start: s.watch_on_start(),
            auto_hide: s.auto_hide(),
            watch_interval_ms: s.watch_interval_ms(),
            hide_delay_ms: s.hide_delay_ms(),
            settle_delay_ms: s.settle_delay_ms(),
            game_context_enabled: s.game_context_enabled(),
            glossary_enabled: s.glossary_enabled(),
            glossary_path: s.glossary_path().map(Path::to_path_buf),
            monitor: MonitorSelectionJson::from_domain(s.monitor()),
        }
    }

    fn into_domain(self) -> Result<Settings, SettingsError> {
        let base_url = match self.base_url.as_deref() {
            Some(raw) => BaseUrl::new(raw)?,
            None => self.provider.default_base_url(),
        };
        let model = match self.model.as_deref() {
            Some(raw) => ModelName::new(raw)?,
            None => self.provider.default_model(),
        };
        let provider = ProviderConfig::builder()
            .kind(self.provider)
            .base_url(base_url)
            .model(model)
            .build();
        let monitor = self.monitor.into_domain()?;
        Ok(Settings::builder()
            .translate_hotkey(HotkeyCombo::parse(&self.translate_hotkey)?)
            .toggle_watch_hotkey(HotkeyCombo::parse(&self.toggle_watch_hotkey)?)
            .dismiss_hotkey(HotkeyCombo::parse(&self.dismiss_hotkey)?)
            .cycle_speed_hotkey(HotkeyCombo::parse(&self.cycle_speed_hotkey)?)
            .target_language(LanguageCode::new(&self.target_language)?)
            .additional_languages(
                self.additional_languages
                    .iter()
                    .map(|l| LanguageCode::new(l))
                    .collect::<Result<Vec<_>, _>>()?,
            )
            .source_language(LanguageCode::new(&self.source_language)?)
            .provider(provider)
            .reveal_speed(self.reveal_speed)
            .show_original(self.show_original)
            .watch_on_start(self.watch_on_start)
            .auto_hide(self.auto_hide)
            .watch_interval_ms(self.watch_interval_ms)
            .hide_delay_ms(self.hide_delay_ms)
            .settle_delay_ms(self.settle_delay_ms)
            .game_context_enabled(self.game_context_enabled)
            .glossary_enabled(self.glossary_enabled)
            .maybe_glossary_path(self.glossary_path)
            .monitor(monitor)
            .build())
    }
}
