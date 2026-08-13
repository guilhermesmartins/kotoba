use std::path::PathBuf;

use crate::domain::error::DomainError;
use crate::domain::hotkey::HotkeyCombo;
use crate::domain::language::LanguageCode;
use crate::domain::monitor::MonitorSelection;
use crate::domain::provider::ProviderConfig;
use crate::domain::typewriter::TypewriterSpeed;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModelName(String);

impl ModelName {
    pub fn new(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DomainError::EmptyModelName);
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub(crate) fn from_default(raw: &'static str) -> Self {
        Self(raw.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, bon::Builder)]
pub struct Settings {
    translate_hotkey: HotkeyCombo,
    toggle_watch_hotkey: HotkeyCombo,
    dismiss_hotkey: HotkeyCombo,
    cycle_speed_hotkey: HotkeyCombo,
    target_language: LanguageCode,
    /// Extra languages rendered under the primary one. Modelled as a tail
    /// rather than a list-with-a-first so "at least one target language" is
    /// structural rather than validated.
    #[builder(default)]
    additional_languages: Vec<LanguageCode>,
    #[builder(default = LanguageCode::japanese())]
    source_language: LanguageCode,
    provider: ProviderConfig,
    #[builder(default = TypewriterSpeed::Normal)]
    reveal_speed: TypewriterSpeed,
    /// kotoba reads the original line *off the screen*, so it is already
    /// visible behind the band — repeating it is duplication, not context.
    /// Off by default; `--show-original` brings it back for cases where the
    /// source text vanishes (hard subs, fast cuts) or you want to check what
    /// the model actually read.
    #[builder(default = false)]
    show_original: bool,
    #[builder(default = true)]
    watch_on_start: bool,
    #[builder(default = true)]
    auto_hide: bool,
    #[builder(default = 500)]
    watch_interval_ms: u64,
    /// How long the band stays up after the dialogue leaves the screen.
    /// Long enough to survive a pause between lines, short enough that a
    /// stale subtitle does not sit over gameplay.
    #[builder(default = 2000)]
    hide_delay_ms: u64,
    /// How long the on-screen text must hold still before it is worth an API
    /// call. Filters the OCR jitter of animated scenes, which otherwise fires
    /// a request per tick that the next tick cancels.
    #[builder(default = 500)]
    settle_delay_ms: u64,
    #[builder(default = true)]
    game_context_enabled: bool,
    #[builder(default = true)]
    glossary_enabled: bool,
    glossary_path: Option<PathBuf>,
    #[builder(default = MonitorSelection::Primary)]
    monitor: MonitorSelection,
}

impl Settings {
    pub fn translate_hotkey(&self) -> &HotkeyCombo {
        &self.translate_hotkey
    }
    pub fn toggle_watch_hotkey(&self) -> &HotkeyCombo {
        &self.toggle_watch_hotkey
    }
    pub fn dismiss_hotkey(&self) -> &HotkeyCombo {
        &self.dismiss_hotkey
    }
    pub fn cycle_speed_hotkey(&self) -> &HotkeyCombo {
        &self.cycle_speed_hotkey
    }
    pub fn target_language(&self) -> &LanguageCode {
        &self.target_language
    }
    pub fn additional_languages(&self) -> &[LanguageCode] {
        &self.additional_languages
    }
    /// Every target language, primary first — the order the band stacks them.
    pub fn target_languages(&self) -> Vec<LanguageCode> {
        std::iter::once(self.target_language.clone())
            .chain(self.additional_languages.iter().cloned())
            .collect()
    }
    pub fn source_language(&self) -> &LanguageCode {
        &self.source_language
    }
    pub fn provider(&self) -> &ProviderConfig {
        &self.provider
    }
    pub fn reveal_speed(&self) -> TypewriterSpeed {
        self.reveal_speed
    }
    pub fn show_original(&self) -> bool {
        self.show_original
    }
    pub fn watch_on_start(&self) -> bool {
        self.watch_on_start
    }
    pub fn auto_hide(&self) -> bool {
        self.auto_hide
    }
    pub fn watch_interval_ms(&self) -> u64 {
        self.watch_interval_ms
    }
    pub fn hide_delay_ms(&self) -> u64 {
        self.hide_delay_ms
    }
    pub fn settle_delay_ms(&self) -> u64 {
        self.settle_delay_ms
    }
    pub fn game_context_enabled(&self) -> bool {
        self.game_context_enabled
    }
    pub fn glossary_enabled(&self) -> bool {
        self.glossary_enabled
    }
    pub fn glossary_path(&self) -> Option<&std::path::Path> {
        self.glossary_path.as_deref()
    }
    pub fn monitor(&self) -> &MonitorSelection {
        &self.monitor
    }

    pub fn with_translate_hotkey(self, translate_hotkey: HotkeyCombo) -> Self {
        Self {
            translate_hotkey,
            ..self
        }
    }

    pub fn with_toggle_watch_hotkey(self, toggle_watch_hotkey: HotkeyCombo) -> Self {
        Self {
            toggle_watch_hotkey,
            ..self
        }
    }

    pub fn with_dismiss_hotkey(self, dismiss_hotkey: HotkeyCombo) -> Self {
        Self {
            dismiss_hotkey,
            ..self
        }
    }

    pub fn with_cycle_speed_hotkey(self, cycle_speed_hotkey: HotkeyCombo) -> Self {
        Self {
            cycle_speed_hotkey,
            ..self
        }
    }

    pub fn with_target_language(self, target_language: LanguageCode) -> Self {
        Self {
            target_language,
            ..self
        }
    }

    /// Replace the whole target list at once. The head becomes the primary
    /// language, so the caller cannot leave the settings with none.
    pub fn with_target_languages(
        self,
        primary: LanguageCode,
        additional: Vec<LanguageCode>,
    ) -> Self {
        Self {
            target_language: primary,
            additional_languages: additional,
            ..self
        }
    }

    pub fn with_source_language(self, source_language: LanguageCode) -> Self {
        Self {
            source_language,
            ..self
        }
    }

    pub fn with_provider(self, provider: ProviderConfig) -> Self {
        Self { provider, ..self }
    }

    pub fn with_reveal_speed(self, reveal_speed: TypewriterSpeed) -> Self {
        Self {
            reveal_speed,
            ..self
        }
    }

    pub fn with_show_original(self, show_original: bool) -> Self {
        Self {
            show_original,
            ..self
        }
    }

    pub fn with_watch_on_start(self, watch_on_start: bool) -> Self {
        Self {
            watch_on_start,
            ..self
        }
    }

    pub fn with_auto_hide(self, auto_hide: bool) -> Self {
        Self { auto_hide, ..self }
    }

    pub fn with_watch_interval_ms(self, watch_interval_ms: u64) -> Self {
        Self {
            watch_interval_ms,
            ..self
        }
    }

    pub fn with_hide_delay_ms(self, hide_delay_ms: u64) -> Self {
        Self {
            hide_delay_ms,
            ..self
        }
    }

    pub fn with_settle_delay_ms(self, settle_delay_ms: u64) -> Self {
        Self {
            settle_delay_ms,
            ..self
        }
    }

    pub fn with_game_context_enabled(self, game_context_enabled: bool) -> Self {
        Self {
            game_context_enabled,
            ..self
        }
    }

    pub fn with_glossary_enabled(self, glossary_enabled: bool) -> Self {
        Self {
            glossary_enabled,
            ..self
        }
    }

    pub fn with_glossary_path(self, glossary_path: Option<PathBuf>) -> Self {
        Self {
            glossary_path,
            ..self
        }
    }

    pub fn with_monitor(self, monitor: MonitorSelection) -> Self {
        Self { monitor, ..self }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::domain::provider::ProviderKind;

    fn fixture() -> Settings {
        Settings::builder()
            .translate_hotkey(HotkeyCombo::parse("Cmd+Shift+T").unwrap())
            .toggle_watch_hotkey(HotkeyCombo::parse("Cmd+Shift+W").unwrap())
            .dismiss_hotkey(HotkeyCombo::parse("Cmd+Shift+D").unwrap())
            .cycle_speed_hotkey(HotkeyCombo::parse("Cmd+Shift+S").unwrap())
            .target_language(LanguageCode::english())
            .provider(ProviderConfig::default_for(ProviderKind::OpenAi))
            .build()
    }

    #[test]
    fn model_name_accepts_non_empty() {
        let m = ModelName::new("gpt-4.1").unwrap();
        assert_eq!(m.as_str(), "gpt-4.1");
    }

    #[test]
    fn model_name_trims() {
        let m = ModelName::new("  gpt-4.1  ").unwrap();
        assert_eq!(m.as_str(), "gpt-4.1");
    }

    #[test]
    fn model_name_rejects_empty() {
        assert_eq!(ModelName::new(""), Err(DomainError::EmptyModelName));
    }

    #[test]
    fn defaults_match_the_product_brief() {
        let s = fixture();
        assert_eq!(s.target_language().as_str(), "en");
        assert_eq!(s.source_language().as_str(), "ja");
        assert_eq!(s.reveal_speed(), TypewriterSpeed::Normal);
        // The source text is already on screen behind the band.
        assert!(!s.show_original());
        assert!(s.watch_on_start());
        assert!(s.auto_hide());
        assert_eq!(s.watch_interval_ms(), 500);
        assert_eq!(s.hide_delay_ms(), 2000);
        assert_eq!(s.settle_delay_ms(), 500);
        assert!(s.game_context_enabled());
        assert!(s.glossary_enabled());
        assert_eq!(s.glossary_path(), None);
        assert_eq!(s.monitor(), &MonitorSelection::Primary);
        assert_eq!(s.provider().kind(), ProviderKind::OpenAi);
    }

    #[test]
    fn with_reveal_speed_returns_new_settings() {
        let s = fixture();
        let s2 = s.clone().with_reveal_speed(TypewriterSpeed::Fast);
        assert_eq!(s.reveal_speed(), TypewriterSpeed::Normal);
        assert_eq!(s2.reveal_speed(), TypewriterSpeed::Fast);
    }

    #[test]
    fn with_target_language_returns_new_settings() {
        let s = fixture();
        let s2 = s
            .clone()
            .with_target_language(LanguageCode::new("pt-BR").unwrap());
        assert_eq!(s.target_language().as_str(), "en");
        assert_eq!(s2.target_language().as_str(), "pt-br");
    }

    #[test]
    fn with_watch_on_start_toggles() {
        let s = fixture();
        let s2 = s.clone().with_watch_on_start(false);
        assert!(s.watch_on_start());
        assert!(!s2.watch_on_start());
    }

    #[test]
    fn with_auto_hide_toggles() {
        let s = fixture();
        let s2 = s.clone().with_auto_hide(false);
        assert!(s.auto_hide());
        assert!(!s2.auto_hide());
    }

    #[test]
    fn with_provider_swaps_provider() {
        let s = fixture();
        let s2 = s
            .clone()
            .with_provider(ProviderConfig::default_for(ProviderKind::OpenRouter));
        assert_eq!(s.provider().kind(), ProviderKind::OpenAi);
        assert_eq!(s2.provider().kind(), ProviderKind::OpenRouter);
        assert_eq!(s2.provider().model().as_str(), "openai/gpt-4.1-mini");
    }

    #[test]
    fn with_show_original_toggles() {
        let s = fixture();
        let s2 = s.clone().with_show_original(true);
        assert!(!s.show_original());
        assert!(s2.show_original());
    }

    #[test]
    fn hotkey_accessors_round_trip() {
        let s = fixture();
        assert_eq!(s.translate_hotkey().to_string(), "Cmd+Shift+T");
        assert_eq!(s.toggle_watch_hotkey().to_string(), "Cmd+Shift+W");
        assert_eq!(s.dismiss_hotkey().to_string(), "Cmd+Shift+D");
        assert_eq!(s.cycle_speed_hotkey().to_string(), "Cmd+Shift+S");
    }
}
