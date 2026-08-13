use crate::domain::error::DomainError;
use crate::domain::glossary::{Glossary, GlossaryEntry};
use crate::domain::hotkey::HotkeyCombo;
use crate::domain::language::{LanguageCode, TargetLanguages};
use crate::domain::monitor::MonitorSelection;
use crate::domain::provider::{BaseUrl, ProviderConfig, ProviderKind};
use crate::domain::settings::{ModelName, Settings};
use crate::domain::typewriter::TypewriterSpeed;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftField {
    TranslateHotkey,
    ToggleWatchHotkey,
    DismissHotkey,
    CycleSpeedHotkey,
    TargetLanguage,
    SourceLanguage,
    BaseUrl,
    Model,
    WatchIntervalMs,
}

impl DraftField {
    pub fn label(&self) -> &'static str {
        match self {
            Self::TranslateHotkey => "Translate-now hotkey",
            Self::ToggleWatchHotkey => "Toggle-watch hotkey",
            Self::DismissHotkey => "Dismiss hotkey",
            Self::CycleSpeedHotkey => "Cycle-speed hotkey",
            Self::TargetLanguage => "Target language(s)",
            Self::SourceLanguage => "Source language",
            Self::BaseUrl => "Base URL",
            Self::Model => "Model",
            Self::WatchIntervalMs => "Watch interval (ms)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DraftError {
    #[error("field {0:?}: {1}")]
    Field(DraftField, DomainError),
    #[error("field {0:?}: not a valid unsigned integer ({1:?})")]
    NotAnInteger(DraftField, String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftSettings {
    pub translate_hotkey: String,
    pub toggle_watch_hotkey: String,
    pub dismiss_hotkey: String,
    pub cycle_speed_hotkey: String,
    pub target_language: String,
    pub source_language: String,
    pub provider: ProviderKind,
    pub base_url: String,
    pub model: String,
    pub reveal_speed: TypewriterSpeed,
    pub show_original: bool,
    pub watch_on_start: bool,
    pub auto_hide: bool,
    pub watch_interval_ms: String,
    pub game_context_enabled: bool,
    pub monitor: MonitorSelection,
}

impl DraftSettings {
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            translate_hotkey: s.translate_hotkey().to_string(),
            toggle_watch_hotkey: s.toggle_watch_hotkey().to_string(),
            dismiss_hotkey: s.dismiss_hotkey().to_string(),
            cycle_speed_hotkey: s.cycle_speed_hotkey().to_string(),
            target_language: std::iter::once(s.target_language().as_str())
                .chain(s.additional_languages().iter().map(LanguageCode::as_str))
                .collect::<Vec<_>>()
                .join(","),
            source_language: s.source_language().as_str().to_owned(),
            provider: s.provider().kind(),
            base_url: s.provider().base_url().as_str().to_owned(),
            model: s.provider().model().as_str().to_owned(),
            reveal_speed: s.reveal_speed(),
            show_original: s.show_original(),
            watch_on_start: s.watch_on_start(),
            auto_hide: s.auto_hide(),
            watch_interval_ms: s.watch_interval_ms().to_string(),
            game_context_enabled: s.game_context_enabled(),
            monitor: s.monitor().clone(),
        }
    }

    /// Switch provider and reset the endpoint fields to the new provider's
    /// defaults — a base URL/model for one provider is meaningless under
    /// another.
    pub fn switch_provider(&mut self, kind: ProviderKind) {
        if self.provider == kind {
            return;
        }
        self.provider = kind;
        self.base_url = kind.default_base_url().as_str().to_owned();
        self.model = kind.default_model().as_str().to_owned();
    }

    pub fn try_into_settings(&self) -> Result<Settings, DraftError> {
        let translate = HotkeyCombo::parse(&self.translate_hotkey)
            .map_err(|e| DraftError::Field(DraftField::TranslateHotkey, e))?;
        let toggle_watch = HotkeyCombo::parse(&self.toggle_watch_hotkey)
            .map_err(|e| DraftError::Field(DraftField::ToggleWatchHotkey, e))?;
        let dismiss = HotkeyCombo::parse(&self.dismiss_hotkey)
            .map_err(|e| DraftError::Field(DraftField::DismissHotkey, e))?;
        let cycle_speed = HotkeyCombo::parse(&self.cycle_speed_hotkey)
            .map_err(|e| DraftError::Field(DraftField::CycleSpeedHotkey, e))?;
        let targets = TargetLanguages::parse(&self.target_language)
            .map_err(|e| DraftError::Field(DraftField::TargetLanguage, e))?;
        let source = LanguageCode::new(&self.source_language)
            .map_err(|e| DraftError::Field(DraftField::SourceLanguage, e))?;
        let base_url =
            BaseUrl::new(&self.base_url).map_err(|e| DraftError::Field(DraftField::BaseUrl, e))?;
        let model =
            ModelName::new(&self.model).map_err(|e| DraftError::Field(DraftField::Model, e))?;
        let interval: u64 = self.watch_interval_ms.trim().parse().map_err(|_| {
            DraftError::NotAnInteger(DraftField::WatchIntervalMs, self.watch_interval_ms.clone())
        })?;

        Ok(Settings::builder()
            .translate_hotkey(translate)
            .toggle_watch_hotkey(toggle_watch)
            .dismiss_hotkey(dismiss)
            .cycle_speed_hotkey(cycle_speed)
            .target_language(targets.primary().clone())
            .additional_languages(targets.additional().to_vec())
            .source_language(source)
            .provider(
                ProviderConfig::builder()
                    .kind(self.provider)
                    .base_url(base_url)
                    .model(model)
                    .build(),
            )
            .reveal_speed(self.reveal_speed)
            .show_original(self.show_original)
            .watch_on_start(self.watch_on_start)
            .auto_hide(self.auto_hide)
            .watch_interval_ms(interval)
            .game_context_enabled(self.game_context_enabled)
            .monitor(self.monitor.clone())
            .build())
    }

    pub fn field_error(&self, field: DraftField) -> Option<String> {
        match field {
            DraftField::TranslateHotkey => HotkeyCombo::parse(&self.translate_hotkey)
                .err()
                .map(|e| format!("{e}")),
            DraftField::ToggleWatchHotkey => HotkeyCombo::parse(&self.toggle_watch_hotkey)
                .err()
                .map(|e| format!("{e}")),
            DraftField::DismissHotkey => HotkeyCombo::parse(&self.dismiss_hotkey)
                .err()
                .map(|e| format!("{e}")),
            DraftField::CycleSpeedHotkey => HotkeyCombo::parse(&self.cycle_speed_hotkey)
                .err()
                .map(|e| format!("{e}")),
            DraftField::TargetLanguage => TargetLanguages::parse(&self.target_language)
                .err()
                .map(|e| format!("{e}")),
            DraftField::SourceLanguage => LanguageCode::new(&self.source_language)
                .err()
                .map(|e| format!("{e}")),
            DraftField::BaseUrl => BaseUrl::new(&self.base_url).err().map(|e| format!("{e}")),
            DraftField::Model => ModelName::new(&self.model).err().map(|e| format!("{e}")),
            DraftField::WatchIntervalMs => match self.watch_interval_ms.trim().parse::<u64>() {
                Ok(_) => None,
                Err(_) => Some(format!("not an integer: {:?}", self.watch_interval_ms)),
            },
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DraftGlossaryEntry {
    pub source: String,
    pub target: String,
    pub notes: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DraftGlossary {
    pub enabled: bool,
    pub entries: Vec<DraftGlossaryEntry>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DraftGlossaryError {
    #[error("entry {index}: {source}")]
    Entry { index: usize, source: DomainError },
}

impl DraftGlossary {
    pub fn from_domain(enabled: bool, glossary: &Glossary) -> Self {
        Self {
            enabled,
            entries: glossary
                .entries()
                .iter()
                .map(|e| DraftGlossaryEntry {
                    source: e.source().to_owned(),
                    target: e.target().to_owned(),
                    notes: e.notes().unwrap_or("").to_owned(),
                })
                .collect(),
        }
    }

    pub fn try_into_glossary(&self) -> Result<Glossary, DraftGlossaryError> {
        let mut out = Vec::with_capacity(self.entries.len());
        for (index, e) in self.entries.iter().enumerate() {
            let notes = if e.notes.trim().is_empty() {
                None
            } else {
                Some(e.notes.as_str())
            };
            let entry = GlossaryEntry::new(&e.source, &e.target, notes)
                .map_err(|source| DraftGlossaryError::Entry { index, source })?;
            out.push(entry);
        }
        Ok(Glossary::new(out))
    }

    pub fn push_blank(&mut self) {
        self.entries.push(DraftGlossaryEntry::default());
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.entries.len() {
            self.entries.remove(index);
        }
    }

    pub fn entry_error(&self, index: usize) -> Option<String> {
        let e = self.entries.get(index)?;
        let notes = if e.notes.trim().is_empty() {
            None
        } else {
            Some(e.notes.as_str())
        };
        GlossaryEntry::new(&e.source, &e.target, notes)
            .err()
            .map(|err| format!("{err}"))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn sample_settings() -> Settings {
        Settings::builder()
            .translate_hotkey(HotkeyCombo::parse("Cmd+Shift+T").unwrap())
            .toggle_watch_hotkey(HotkeyCombo::parse("Cmd+Shift+W").unwrap())
            .dismiss_hotkey(HotkeyCombo::parse("Cmd+Shift+D").unwrap())
            .cycle_speed_hotkey(HotkeyCombo::parse("Cmd+Shift+S").unwrap())
            .target_language(LanguageCode::english())
            .provider(ProviderConfig::default_for(ProviderKind::OpenAi))
            .reveal_speed(TypewriterSpeed::Fast)
            // Non-default, so the round-trip genuinely proves it is carried.
            .show_original(true)
            .watch_interval_ms(750)
            .build()
    }

    #[test]
    fn from_settings_captures_every_field() {
        let draft = DraftSettings::from_settings(&sample_settings());
        assert_eq!(draft.translate_hotkey, "Cmd+Shift+T");
        assert_eq!(draft.toggle_watch_hotkey, "Cmd+Shift+W");
        assert_eq!(draft.dismiss_hotkey, "Cmd+Shift+D");
        assert_eq!(draft.cycle_speed_hotkey, "Cmd+Shift+S");
        assert_eq!(draft.target_language, "en");
        assert_eq!(draft.source_language, "ja");
        assert_eq!(draft.provider, ProviderKind::OpenAi);
        assert_eq!(draft.base_url, "https://api.openai.com/v1");
        assert_eq!(draft.model, "gpt-4.1-mini");
        assert_eq!(draft.reveal_speed, TypewriterSpeed::Fast);
        assert!(draft.show_original);
        assert!(draft.watch_on_start);
        assert!(draft.auto_hide);
        assert_eq!(draft.watch_interval_ms, "750");
        assert!(draft.game_context_enabled);
    }

    #[test]
    fn round_trip_preserves_settings() {
        let original = sample_settings();
        let draft = DraftSettings::from_settings(&original);
        let restored = draft.try_into_settings().unwrap();
        assert_eq!(restored, original);
    }

    #[test]
    fn switch_provider_resets_endpoint_defaults() {
        let mut draft = DraftSettings::from_settings(&sample_settings());
        draft.switch_provider(ProviderKind::OpenRouter);
        assert_eq!(draft.provider, ProviderKind::OpenRouter);
        assert_eq!(draft.base_url, "https://openrouter.ai/api/v1");
        assert_eq!(draft.model, "openai/gpt-4.1-mini");
    }

    #[test]
    fn switch_to_same_provider_keeps_custom_fields() {
        let mut draft = DraftSettings::from_settings(&sample_settings());
        draft.base_url = "http://localhost:8080/v1".into();
        draft.switch_provider(ProviderKind::OpenAi);
        assert_eq!(draft.base_url, "http://localhost:8080/v1");
    }

    #[test]
    fn try_into_settings_rejects_bad_hotkey() {
        let mut draft = DraftSettings::from_settings(&sample_settings());
        draft.translate_hotkey = "garbage".into();
        let err = draft.try_into_settings().unwrap_err();
        assert!(matches!(
            err,
            DraftError::Field(DraftField::TranslateHotkey, _)
        ));
    }

    #[test]
    fn try_into_settings_rejects_bad_base_url() {
        let mut draft = DraftSettings::from_settings(&sample_settings());
        draft.base_url = "not-a-url".into();
        let err = draft.try_into_settings().unwrap_err();
        assert!(matches!(err, DraftError::Field(DraftField::BaseUrl, _)));
    }

    #[test]
    fn try_into_settings_rejects_non_integer_interval() {
        let mut draft = DraftSettings::from_settings(&sample_settings());
        draft.watch_interval_ms = "soon".into();
        let err = draft.try_into_settings().unwrap_err();
        assert!(matches!(
            err,
            DraftError::NotAnInteger(DraftField::WatchIntervalMs, _)
        ));
    }

    #[test]
    fn field_error_none_for_valid_draft() {
        let draft = DraftSettings::from_settings(&sample_settings());
        for field in [
            DraftField::TranslateHotkey,
            DraftField::ToggleWatchHotkey,
            DraftField::DismissHotkey,
            DraftField::CycleSpeedHotkey,
            DraftField::TargetLanguage,
            DraftField::SourceLanguage,
            DraftField::BaseUrl,
            DraftField::Model,
            DraftField::WatchIntervalMs,
        ] {
            assert_eq!(
                draft.field_error(field.clone()),
                None,
                "expected no error for {field:?}"
            );
        }
    }

    #[test]
    fn glossary_draft_round_trip_preserves_entries() {
        let g = Glossary::new(vec![
            GlossaryEntry::new("ナルト", "Naruto", Some("main char")).unwrap(),
        ]);
        let draft = DraftGlossary::from_domain(true, &g);
        let restored = draft.try_into_glossary().unwrap();
        assert_eq!(restored, g);
    }

    #[test]
    fn glossary_draft_rejects_empty_source() {
        let mut draft = DraftGlossary::default();
        draft.push_blank();
        draft.entries[0].target = "Naruto".into();
        let err = draft.try_into_glossary().unwrap_err();
        assert!(matches!(
            err,
            DraftGlossaryError::Entry {
                index: 0,
                source: DomainError::EmptyGlossarySource
            }
        ));
    }

    #[test]
    fn glossary_draft_entry_error_pinpoints_bad_row() {
        let mut draft = DraftGlossary::default();
        draft.push_blank();
        draft.push_blank();
        draft.entries[0].source = "ok-source".into();
        draft.entries[0].target = "ok-target".into();
        draft.entries[1].source = "only-source".into();
        assert_eq!(draft.entry_error(0), None);
        assert!(draft.entry_error(1).is_some());
    }
}
