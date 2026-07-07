use std::path::PathBuf;
use std::sync::Arc;

use crate::adapters::monitor_xcap::XcapMonitorRegistry;
use crate::adapters::settings_ui::draft::{DraftField, DraftGlossary, DraftSettings};
use crate::domain::glossary::Glossary;
use crate::domain::monitor::{MonitorInfo, MonitorName, MonitorSelection};
use crate::domain::provider::{ApiKey, ProviderKind, SecretRef};
use crate::domain::settings::Settings;
use crate::domain::typewriter::TypewriterSpeed;
use crate::ports::glossary_store::{GlossaryError, GlossaryStore};
use crate::ports::monitor_registry::MonitorRegistry;
use crate::ports::secret_store::SecretStore;
use crate::ports::settings_store::{SettingsError, SettingsStore};

const TARGET_LANGUAGES: &[&str] = &["en", "pt-BR", "ru", "es", "fr", "de", "zh", "ko", "ja"];
const SOURCE_LANGUAGES: &[&str] = &[
    "ja", "zh-Hans", "zh-Hant", "ko", "en", "ru", "es", "fr", "de",
];

#[derive(Debug, Clone, thiserror::Error)]
pub enum SettingsUiError {
    #[error("settings load failed: {0}")]
    Load(String),
    #[error("settings UI launch failed: {0}")]
    Launch(String),
}

#[derive(Debug, Clone)]
enum SaveStatus {
    Idle,
    Ok(String),
    Err(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseRequest {
    None,
    Confirmed,
}

pub fn run_settings_ui<S, G, K>(
    store: Arc<S>,
    glossary_store: Arc<G>,
    secret_store: Arc<K>,
    save_path: Option<PathBuf>,
) -> Result<(), SettingsUiError>
where
    S: SettingsStore + 'static,
    G: GlossaryStore + 'static,
    K: SecretStore + 'static,
{
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| SettingsUiError::Launch(format!("tokio runtime: {e}")))?;

    let loaded = runtime
        .block_on(async { store.load().await })
        .map_err(|e| SettingsUiError::Load(format!("{e}")))?;

    let loaded_glossary = runtime
        .block_on(async { glossary_store.load().await })
        .unwrap_or_else(|e| {
            tracing::warn!(target: "kotoba::settings_ui", error = %e, "glossary load failed; starting empty");
            Glossary::default()
        });

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([720.0, 760.0])
            .with_min_inner_size([520.0, 520.0])
            .with_title("kotoba - Settings"),
        ..Default::default()
    };

    let store_for_app: Arc<dyn SettingsStore> = store;
    let glossary_for_app: Arc<dyn GlossaryStore> = glossary_store;
    let secret_for_app: Arc<dyn SecretStore> = secret_store;
    let monitors = XcapMonitorRegistry::new().enumerate().unwrap_or_default();
    let app = SettingsApp::new(
        loaded,
        loaded_glossary,
        store_for_app,
        glossary_for_app,
        secret_for_app,
        runtime,
        save_path,
        monitors,
    );

    eframe::run_native(
        "kotoba-settings",
        native_options,
        Box::new(|_cc| Ok(Box::new(app))),
    )
    .map_err(|e| SettingsUiError::Launch(format!("{e}")))?;

    Ok(())
}

/// Where the effective API key for the selected provider comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum KeyPresence {
    EnvOverride,
    Keyring,
    Missing,
}

struct SettingsApp {
    draft: DraftSettings,
    glossary_draft: DraftGlossary,
    store: Arc<dyn SettingsStore>,
    glossary_store: Arc<dyn GlossaryStore>,
    secret_store: Arc<dyn SecretStore>,
    runtime: tokio::runtime::Runtime,
    save_path: Option<PathBuf>,
    save_status: SaveStatus,
    glossary_save_status: SaveStatus,
    key_input: String,
    key_status: SaveStatus,
    pending_close: CloseRequest,
    show_restore_confirm: bool,
    available_monitors: Vec<MonitorInfo>,
}

impl SettingsApp {
    #[allow(clippy::too_many_arguments)]
    fn new(
        original: Settings,
        loaded_glossary: Glossary,
        store: Arc<dyn SettingsStore>,
        glossary_store: Arc<dyn GlossaryStore>,
        secret_store: Arc<dyn SecretStore>,
        runtime: tokio::runtime::Runtime,
        save_path: Option<PathBuf>,
        available_monitors: Vec<MonitorInfo>,
    ) -> Self {
        let draft = DraftSettings::from_settings(&original);
        let glossary_draft =
            DraftGlossary::from_domain(original.glossary_enabled(), &loaded_glossary);
        Self {
            draft,
            glossary_draft,
            store,
            glossary_store,
            secret_store,
            runtime,
            save_path,
            save_status: SaveStatus::Idle,
            glossary_save_status: SaveStatus::Idle,
            key_input: String::new(),
            key_status: SaveStatus::Idle,
            pending_close: CloseRequest::None,
            show_restore_confirm: false,
            available_monitors,
        }
    }

    fn key_presence(&self) -> KeyPresence {
        let kind = self.draft.provider;
        let env_present = std::env::var(kind.env_var())
            .ok()
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);
        if env_present {
            return KeyPresence::EnvOverride;
        }
        match self.secret_store.get(&SecretRef::for_provider(kind)) {
            Ok(Some(_)) => KeyPresence::Keyring,
            Ok(None) | Err(_) => KeyPresence::Missing,
        }
    }

    fn save_key(&mut self) {
        let kind = self.draft.provider;
        let key = match ApiKey::new(&self.key_input) {
            Ok(k) => k,
            Err(e) => {
                self.key_status = SaveStatus::Err(format!("{e}"));
                return;
            }
        };
        match self
            .secret_store
            .set(&SecretRef::for_provider(kind), &key)
        {
            Ok(()) => {
                self.key_input.clear();
                self.key_status =
                    SaveStatus::Ok(format!("{} key stored in the OS keychain", kind.label()));
            }
            Err(e) => {
                self.key_status = SaveStatus::Err(format!("{e}"));
            }
        }
    }

    fn clear_key(&mut self) {
        let kind = self.draft.provider;
        match self.secret_store.delete(&SecretRef::for_provider(kind)) {
            Ok(()) => {
                self.key_status =
                    SaveStatus::Ok(format!("{} key removed from the keychain", kind.label()));
            }
            Err(e) => {
                self.key_status = SaveStatus::Err(format!("{e}"));
            }
        }
    }

    fn try_save(&mut self) {
        let settings = match self.draft.try_into_settings() {
            Ok(s) => s.with_glossary_enabled(self.glossary_draft.enabled),
            Err(e) => {
                self.save_status = SaveStatus::Err(format!("{e}"));
                return;
            }
        };
        let store = Arc::clone(&self.store);
        let result: Result<(), SettingsError> = self
            .runtime
            .block_on(async move { store.save(&settings).await });
        match result {
            Ok(()) => {
                let suffix = match &self.save_path {
                    Some(p) => format!(" to {}", p.display()),
                    None => String::new(),
                };
                self.save_status = SaveStatus::Ok(format!("Saved{suffix}"));
            }
            Err(e) => {
                self.save_status = SaveStatus::Err(format!("{e}"));
            }
        }
    }

    fn try_save_glossary(&mut self) {
        let glossary = match self.glossary_draft.try_into_glossary() {
            Ok(g) => g,
            Err(e) => {
                self.glossary_save_status = SaveStatus::Err(format!("{e}"));
                return;
            }
        };
        let count = glossary.len();
        let store = Arc::clone(&self.glossary_store);
        let result: Result<(), GlossaryError> = self
            .runtime
            .block_on(async move { store.save(&glossary).await });
        match result {
            Ok(()) => {
                self.glossary_save_status = SaveStatus::Ok(format!(
                    "Saved {count} entries. Restart kotoba for changes to take effect."
                ));
            }
            Err(e) => {
                self.glossary_save_status = SaveStatus::Err(format!("{e}"));
            }
        }
    }

    fn restore_defaults(&mut self) {
        self.draft = default_draft();
        self.save_status = SaveStatus::Idle;
    }
}

impl eframe::App for SettingsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.pending_close == CloseRequest::Confirmed {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }

        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("kotoba Settings");
            ui.add_space(8.0);

            ui.label("Edit settings below. Save persists to disk; Cancel exits without saving.");
            ui.add_space(8.0);

            section_provider(ui, self);
            ui.add_space(12.0);

            section_translation(ui, &mut self.draft);
            ui.add_space(12.0);

            section_subtitle(ui, &mut self.draft);
            ui.add_space(12.0);

            section_hotkeys(ui, &mut self.draft);
            ui.add_space(12.0);

            section_monitor(ui, &mut self.draft, &self.available_monitors);
            ui.add_space(12.0);

            let glossary_save_requested =
                section_glossary(ui, &mut self.glossary_draft, &self.glossary_save_status);
            if glossary_save_requested {
                self.try_save_glossary();
            }
            ui.add_space(16.0);

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    self.try_save();
                }
                if ui.button("Cancel").clicked() {
                    self.pending_close = CloseRequest::Confirmed;
                }
                if ui.button("Restore defaults").clicked() {
                    self.show_restore_confirm = true;
                }
            });

            ui.add_space(6.0);
            status_line(ui, &self.save_status);
        });

        if self.show_restore_confirm {
            let mut do_restore = false;
            let mut close_dialog = false;
            egui::Window::new("Restore defaults?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ui.ctx(), |ui| {
                    ui.label(
                        "Reset every field to the built-in defaults. \
                         Unsaved edits will be lost. Continue?",
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Yes, restore").clicked() {
                            do_restore = true;
                        }
                        if ui.button("No, keep edits").clicked() {
                            close_dialog = true;
                        }
                    });
                });
            if do_restore {
                self.restore_defaults();
                self.show_restore_confirm = false;
            } else if close_dialog {
                self.show_restore_confirm = false;
            }
        }
    }
}

fn status_line(ui: &mut egui::Ui, status: &SaveStatus) {
    match status {
        SaveStatus::Idle => {}
        SaveStatus::Ok(msg) => {
            ui.colored_label(egui::Color32::from_rgb(60, 160, 80), msg);
        }
        SaveStatus::Err(msg) => {
            ui.colored_label(egui::Color32::from_rgb(200, 70, 70), msg);
        }
    }
}

fn section_provider(ui: &mut egui::Ui, app: &mut SettingsApp) {
    egui::CollapsingHeader::new("Provider")
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_sized([170.0, 0.0], egui::Label::new("Provider"));
                let mut selected = app.draft.provider;
                egui::ComboBox::from_id_salt("provider_dropdown")
                    .selected_text(selected.label())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut selected,
                            ProviderKind::OpenAi,
                            ProviderKind::OpenAi.label(),
                        );
                        ui.selectable_value(
                            &mut selected,
                            ProviderKind::OpenRouter,
                            ProviderKind::OpenRouter.label(),
                        );
                    });
                if selected != app.draft.provider {
                    app.draft.switch_provider(selected);
                    app.key_status = SaveStatus::Idle;
                }
            });
            ui.horizontal(|ui| {
                ui.add_sized([170.0, 0.0], egui::Label::new("Base URL"));
                ui.add(egui::TextEdit::singleline(&mut app.draft.base_url).desired_width(320.0));
                validation_indicator(ui, app.draft.field_error(DraftField::BaseUrl));
            });
            ui.horizontal(|ui| {
                ui.add_sized([170.0, 0.0], egui::Label::new("Model"));
                ui.add(egui::TextEdit::singleline(&mut app.draft.model).desired_width(320.0));
                validation_indicator(ui, app.draft.field_error(DraftField::Model));
            });

            ui.add_space(6.0);
            let presence = app.key_presence();
            ui.horizontal(|ui| {
                ui.add_sized([170.0, 0.0], egui::Label::new("API key"));
                match presence {
                    KeyPresence::EnvOverride => {
                        ui.colored_label(
                            egui::Color32::from_rgb(200, 160, 60),
                            format!(
                                "overridden by {} in the environment",
                                app.draft.provider.env_var()
                            ),
                        );
                    }
                    KeyPresence::Keyring => {
                        ui.colored_label(
                            egui::Color32::from_rgb(60, 160, 80),
                            "stored in the OS keychain",
                        );
                    }
                    KeyPresence::Missing => {
                        ui.colored_label(egui::Color32::from_rgb(200, 70, 70), "not set");
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.add_sized([170.0, 0.0], egui::Label::new(""));
                ui.add(
                    egui::TextEdit::singleline(&mut app.key_input)
                        .password(true)
                        .hint_text("paste API key")
                        .desired_width(320.0),
                );
                if ui.button("Store in keychain").clicked() {
                    app.save_key();
                }
                if ui.button("Clear").clicked() {
                    app.clear_key();
                }
            });
            status_line(ui, &app.key_status);
            ui.label(
                "Keys live in the OS keychain (macOS Keychain / Windows Credential \
Manager / Secret Service), never in the settings file. The environment \
variable always wins when set.",
            );
        });
}

fn section_translation(ui: &mut egui::Ui, draft: &mut DraftSettings) {
    egui::CollapsingHeader::new("Translation")
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_sized([170.0, 0.0], egui::Label::new("Target language"));
                egui::ComboBox::from_id_salt("language_dropdown")
                    .selected_text(draft.target_language.clone())
                    .show_ui(ui, |ui| {
                        for code in TARGET_LANGUAGES {
                            ui.selectable_value(
                                &mut draft.target_language,
                                (*code).to_owned(),
                                *code,
                            );
                        }
                    });
                ui.add(egui::TextEdit::singleline(&mut draft.target_language).desired_width(80.0));
                validation_indicator(ui, draft.field_error(DraftField::TargetLanguage));
            });
            ui.horizontal(|ui| {
                ui.add_sized([170.0, 0.0], egui::Label::new("Source language"));
                egui::ComboBox::from_id_salt("source_language_dropdown")
                    .selected_text(draft.source_language.clone())
                    .show_ui(ui, |ui| {
                        for code in SOURCE_LANGUAGES {
                            ui.selectable_value(
                                &mut draft.source_language,
                                (*code).to_owned(),
                                *code,
                            );
                        }
                    });
                ui.add(egui::TextEdit::singleline(&mut draft.source_language).desired_width(80.0));
                validation_indicator(ui, draft.field_error(DraftField::SourceLanguage));
            });
            ui.horizontal(|ui| {
                ui.add_sized([170.0, 0.0], egui::Label::new("Game context"));
                ui.checkbox(
                    &mut draft.game_context_enabled,
                    "tell the AI which game/app is focused",
                );
            });
        });
}

fn section_subtitle(ui: &mut egui::Ui, draft: &mut DraftSettings) {
    egui::CollapsingHeader::new("Subtitle")
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_sized([170.0, 0.0], egui::Label::new("Reveal speed"));
                egui::ComboBox::from_id_salt("reveal_speed_dropdown")
                    .selected_text(speed_label(draft.reveal_speed))
                    .show_ui(ui, |ui| {
                        for speed in [
                            TypewriterSpeed::Slow,
                            TypewriterSpeed::Normal,
                            TypewriterSpeed::Fast,
                            TypewriterSpeed::Immediate,
                        ] {
                            ui.selectable_value(&mut draft.reveal_speed, speed, speed_label(speed));
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.add_sized([170.0, 0.0], egui::Label::new("Original line"));
                ui.checkbox(
                    &mut draft.show_original,
                    "show the original text under the translation",
                );
            });
            ui.horizontal(|ui| {
                ui.add_sized([170.0, 0.0], egui::Label::new("Watch on start"));
                ui.checkbox(
                    &mut draft.watch_on_start,
                    "start watching the screen immediately",
                );
            });
            ui.horizontal(|ui| {
                ui.add_sized([170.0, 0.0], egui::Label::new("Auto-hide"));
                ui.checkbox(
                    &mut draft.auto_hide,
                    "hide the subtitle when the dialogue leaves the screen",
                );
            });
            ui.horizontal(|ui| {
                ui.add_sized([170.0, 0.0], egui::Label::new("Watch interval (ms)"));
                ui.add(
                    egui::TextEdit::singleline(&mut draft.watch_interval_ms).desired_width(120.0),
                );
                validation_indicator(ui, draft.field_error(DraftField::WatchIntervalMs));
            });
        });
}

fn speed_label(s: TypewriterSpeed) -> &'static str {
    match s {
        TypewriterSpeed::Slow => "Slow (30 ms/char)",
        TypewriterSpeed::Normal => "Normal (20 ms/char)",
        TypewriterSpeed::Fast => "Fast (10 ms/char)",
        TypewriterSpeed::Immediate => "Immediate",
    }
}

fn section_hotkeys(ui: &mut egui::Ui, draft: &mut DraftSettings) {
    egui::CollapsingHeader::new("Hotkeys")
        .default_open(true)
        .show(ui, |ui| {
            hotkey_row(ui, "Translate now", &mut draft.translate_hotkey);
            hotkey_row(ui, "Toggle watching", &mut draft.toggle_watch_hotkey);
            hotkey_row(ui, "Dismiss subtitle", &mut draft.dismiss_hotkey);
            hotkey_row(ui, "Cycle reveal speed", &mut draft.cycle_speed_hotkey);
        });
}

fn hotkey_row(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.horizontal(|ui| {
        ui.add_sized([170.0, 0.0], egui::Label::new(label));
        ui.add(egui::TextEdit::singleline(value).desired_width(220.0));
        let err = crate::domain::hotkey::HotkeyCombo::parse(value)
            .err()
            .map(|e| format!("{e}"));
        validation_indicator(ui, err);
    });
}

fn validation_indicator(ui: &mut egui::Ui, err: Option<String>) {
    match err {
        None => {
            ui.colored_label(egui::Color32::from_rgb(60, 160, 80), "OK");
        }
        Some(msg) => {
            ui.colored_label(egui::Color32::from_rgb(200, 70, 70), format!("X {msg}"));
        }
    }
}

fn section_monitor(ui: &mut egui::Ui, draft: &mut DraftSettings, monitors: &[MonitorInfo]) {
    egui::CollapsingHeader::new("Monitor")
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_sized([170.0, 0.0], egui::Label::new("Capture & overlay on"));
                egui::ComboBox::from_id_salt("monitor_dropdown")
                    .selected_text(monitor_selection_label(&draft.monitor, monitors))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut draft.monitor,
                            MonitorSelection::Primary,
                            "Primary (auto)",
                        );
                        for (i, m) in monitors.iter().enumerate() {
                            let label = monitor_entry_label(i, m);
                            let selection = match MonitorName::new(m.name().as_str()) {
                                Ok(name) => MonitorSelection::ByName(name),
                                Err(_) => MonitorSelection::ByIndex(i as u32),
                            };
                            ui.selectable_value(&mut draft.monitor, selection, label);
                        }
                    });
            });
            if monitors.is_empty() {
                ui.label("No monitors detected — leaving Primary as a safe default.");
            }
        });
}

fn monitor_selection_label(selection: &MonitorSelection, monitors: &[MonitorInfo]) -> String {
    match selection {
        MonitorSelection::Primary => "Primary (auto)".to_owned(),
        MonitorSelection::ByIndex(idx) => {
            let i = *idx as usize;
            match monitors.get(i) {
                Some(m) => monitor_entry_label(i, m),
                None => format!("Index {idx} (not connected)"),
            }
        }
        MonitorSelection::ByName(name) => {
            let matched = monitors
                .iter()
                .enumerate()
                .find(|(_, m)| m.name().as_str() == name.as_str());
            match matched {
                Some((i, m)) => monitor_entry_label(i, m),
                None => format!("{} (not connected)", name.as_str()),
            }
        }
    }
}

fn monitor_entry_label(index: usize, info: &MonitorInfo) -> String {
    let primary_badge = if info.is_primary() { " (primary)" } else { "" };
    format!(
        "[{index}] {} - {}x{}{primary_badge}",
        info.name().as_str(),
        info.width(),
        info.height(),
    )
}

fn section_glossary(
    ui: &mut egui::Ui,
    draft: &mut DraftGlossary,
    save_status: &SaveStatus,
) -> bool {
    let mut save_clicked = false;
    egui::CollapsingHeader::new("Glossary")
        .default_open(true)
        .show(ui, |ui| {
            ui.label(
                "Personal translation memory. Source terms are sent to the AI \
with their required translations. Useful for proper nouns: \
\"Naruto\" stays \"Naruto\", not \"whirlpool\".",
            );
            ui.add_space(4.0);
            ui.checkbox(&mut draft.enabled, "Enabled");
            ui.add_space(4.0);

            let mut to_remove: Option<usize> = None;
            for (index, entry) in draft.entries.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut entry.source)
                            .hint_text("source")
                            .desired_width(160.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut entry.target)
                            .hint_text("target")
                            .desired_width(160.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut entry.notes)
                            .hint_text("notes (optional)")
                            .desired_width(180.0),
                    );
                    if ui.button("Delete").clicked() {
                        to_remove = Some(index);
                    }
                });
                let notes = if entry.notes.trim().is_empty() {
                    None
                } else {
                    Some(entry.notes.as_str())
                };
                if let Err(err) = crate::domain::glossary::GlossaryEntry::new(
                    &entry.source,
                    &entry.target,
                    notes,
                ) {
                    ui.colored_label(egui::Color32::from_rgb(200, 70, 70), format!("X {err}"));
                }
            }
            if let Some(index) = to_remove {
                draft.remove(index);
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Add entry").clicked() {
                    draft.push_blank();
                }
                if ui.button("Save glossary").clicked() {
                    save_clicked = true;
                }
            });
            status_line(ui, save_status);
        });
    save_clicked
}

fn default_draft() -> DraftSettings {
    let mac = cfg!(target_os = "macos");
    let modifier = if mac { "Cmd" } else { "Ctrl" };
    DraftSettings {
        translate_hotkey: format!("{modifier}+Shift+T"),
        toggle_watch_hotkey: format!("{modifier}+Shift+W"),
        dismiss_hotkey: format!("{modifier}+Shift+D"),
        cycle_speed_hotkey: format!("{modifier}+Shift+S"),
        target_language: "en".to_owned(),
        source_language: "ja".to_owned(),
        provider: ProviderKind::OpenAi,
        base_url: ProviderKind::OpenAi.default_base_url().as_str().to_owned(),
        model: ProviderKind::OpenAi.default_model().as_str().to_owned(),
        reveal_speed: TypewriterSpeed::Normal,
        show_original: true,
        watch_on_start: true,
        auto_hide: true,
        watch_interval_ms: "500".to_owned(),
        game_context_enabled: true,
        monitor: MonitorSelection::Primary,
    }
}
