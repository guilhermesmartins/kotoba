use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::viewport::ViewportCommand;
use egui::{Color32, Rect, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::adapters::monitor_xcap::XcapMonitorRegistry;
use crate::adapters::kotoba_ui::chrome;
use crate::adapters::kotoba_ui::theme::{self, palette};
use crate::adapters::settings_ui::draft::{DraftField, DraftGlossary, DraftSettings};
use crate::domain::glossary::Glossary;
use crate::domain::monitor::{MonitorInfo, MonitorName, MonitorSelection};
use crate::domain::provider::{ApiKey, ProviderKind, SecretRef};
use crate::domain::settings::Settings;
use crate::domain::typewriter::{Typewriter, TypewriterSpeed};
use crate::ports::glossary_store::{GlossaryError, GlossaryStore};
use crate::ports::monitor_registry::MonitorRegistry;
use crate::ports::secret_store::SecretStore;
use crate::ports::settings_store::{SettingsError, SettingsStore};

const TARGET_LANGUAGES: &[&str] = &["en", "pt-BR", "ru", "es", "fr", "de", "zh", "ko", "ja"];
const SOURCE_LANGUAGES: &[&str] = &[
    "ja", "zh-Hans", "zh-Hant", "ko", "en", "ru", "es", "fr", "de",
];
const QUICK_ADD_TARGETS: &[&str] = &["pt-BR", "es", "fr", "de"];

/// Sample dialogue for the overlay preview panel: an honest demo of the
/// typewriter reveal at the chosen speed, not a claim of live OCR output.
const PREVIEW_LINES: &[(&str, &str)] = &[
    (
        "このボタンを押すと、扉が開くよ。",
        "Press this button and the door will open.",
    ),
    ("まって！ その先は危険だ！", "Wait! It's dangerous up ahead!"),
    ("今日の天気は最高だね。", "The weather today is just perfect."),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Provider,
    Translation,
    Subtitle,
    Hotkeys,
    Monitor,
    Glossary,
}

impl Tab {
    const ALL: [Tab; 6] = [
        Tab::Provider,
        Tab::Translation,
        Tab::Subtitle,
        Tab::Hotkeys,
        Tab::Monitor,
        Tab::Glossary,
    ];

    fn label(self) -> &'static str {
        match self {
            Tab::Provider => "Provider",
            Tab::Translation => "Translation",
            Tab::Subtitle => "Subtitle",
            Tab::Hotkeys => "Hotkeys",
            Tab::Monitor => "Monitor",
            Tab::Glossary => "Glossary",
        }
    }

    fn caption(self) -> &'static str {
        match self {
            Tab::Provider => "どこに たのむ？",
            Tab::Translation => "なにご に する？",
            Tab::Subtitle => "じまく の でかた",
            Tab::Hotkeys => "ショートカット",
            Tab::Monitor => "どの がめん？",
            Tab::Glossary => "じぶん の じしょ",
        }
    }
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
            .with_inner_size([1120.0, 880.0])
            .with_min_inner_size([520.0, 420.0])
            .with_decorations(false)
            .with_title("kotoba - Settings"),
        ..Default::default()
    };

    let store_for_app: Arc<dyn SettingsStore> = store;
    let glossary_for_app: Arc<dyn GlossaryStore> = glossary_store;
    let secret_for_app: Arc<dyn SecretStore> = secret_store;
    let monitors = XcapMonitorRegistry::new().enumerate().unwrap_or_default();

    eframe::run_native(
        "kotoba-settings",
        native_options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            let app = SettingsApp::new(
                &cc.egui_ctx,
                loaded,
                loaded_glossary,
                store_for_app,
                glossary_for_app,
                secret_for_app,
                runtime,
                save_path,
                monitors,
            );
            Ok(Box::new(app))
        }),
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

/// Drives the overlay-preview panel's typewriter demo using the real
/// domain [`Typewriter`], cycling through a few sample lines at whatever
/// reveal speed is currently drafted.
struct PreviewState {
    typewriter: Typewriter,
    line: usize,
    hold_until: Option<Instant>,
    last_tick: Instant,
}

impl PreviewState {
    fn new(speed: TypewriterSpeed) -> Self {
        let mut typewriter = Typewriter::start(speed);
        typewriter.feed(PREVIEW_LINES[0].1);
        typewriter.finalize();
        Self {
            typewriter,
            line: 0,
            hold_until: None,
            last_tick: Instant::now(),
        }
    }

    fn restart_line(&mut self, speed: TypewriterSpeed) {
        self.typewriter = Typewriter::start(speed);
        self.typewriter.feed(PREVIEW_LINES[self.line].1);
        self.typewriter.finalize();
    }

    fn tick(&mut self, speed: TypewriterSpeed) {
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.last_tick);
        self.last_tick = now;

        if self.typewriter.speed() != speed {
            self.restart_line(speed);
        }

        match self.hold_until {
            None => {
                self.typewriter.advance(elapsed);
                if self.typewriter.is_complete() {
                    self.hold_until = Some(now + Duration::from_millis(1600));
                }
            }
            Some(until) if now >= until => {
                self.line = (self.line + 1) % PREVIEW_LINES.len();
                self.hold_until = None;
                self.restart_line(speed);
            }
            Some(_) => {}
        }
    }

    fn current(&self) -> (&'static str, &'static str, usize) {
        let (ja, en) = PREVIEW_LINES[self.line];
        (ja, en, self.typewriter.progress().get())
    }
}

struct SettingsApp {
    tab: Tab,
    mascot: Option<egui::TextureHandle>,
    preview: PreviewState,
    show_preview: bool,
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
        ctx: &egui::Context,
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
        let preview = PreviewState::new(draft.reveal_speed);
        Self {
            tab: Tab::Provider,
            mascot: load_mascot_texture(ctx),
            preview,
            show_preview: true,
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
        match self.secret_store.set(&SecretRef::for_provider(kind), &key) {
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
                self.save_status = SaveStatus::Ok(format!("★ saved{suffix}! ★"));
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

    fn ticker_text(&self) -> String {
        let key_status = match self.key_presence() {
            KeyPresence::EnvOverride => "keys from env var".to_owned(),
            KeyPresence::Keyring => "keys in the keychain, never on disk".to_owned(),
            KeyPresence::Missing => "no API key set".to_owned(),
        };
        format!(
            "★ watch on start: {} ★ {} \u{2192} {} ★ glossary: {} entries ({}) ★ reveal speed: {} ★ {} ★  ",
            if self.draft.watch_on_start { "yes" } else { "no" },
            self.draft.source_language,
            self.draft.target_language,
            self.glossary_draft.entries.len(),
            if self.glossary_draft.enabled { "on" } else { "off" },
            speed_label(self.draft.reveal_speed),
            key_status,
        )
    }

    fn title_text(&self) -> String {
        format!(
            "kotoba ver {} \u{2606} \u{3053}\u{3068}\u{3070} \u{2606} settings",
            env!("CARGO_PKG_VERSION")
        )
    }
}

fn load_mascot_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    const BYTES: &[u8] = include_bytes!("../../../assets/mascot_miku.png");
    let decoded = image::load_from_memory(BYTES).ok()?.to_rgba8();
    let (w, h) = decoded.dimensions();
    let color_image =
        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], decoded.as_raw());
    Some(ctx.load_texture("kotoba-mascot", color_image, egui::TextureOptions::default()))
}

impl eframe::App for SettingsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        crate::adapters::kotoba_ui::adopt_regular_app_presence();
        let ctx = ui.ctx().clone();
        self.preview.tick(self.draft.reveal_speed);

        if self.pending_close == CloseRequest::Confirmed {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }

        let screen_rect = ui.max_rect();
        chrome::resize_handles(&ctx, ui, screen_rect);

        self.window(&ctx, ui, screen_rect);

        chrome::crt_overlay(ui, screen_rect);

        if self.show_restore_confirm {
            self.restore_confirm_dialog(&ctx);
        }

        ctx.request_repaint_after(Duration::from_millis(33));
    }
}

impl SettingsApp {
    fn window(&mut self, ctx: &egui::Context, ui: &mut Ui, rect: Rect) {
        theme::paint_panel(ui, rect, palette::CREAM, 3.0);

        let title_rect = Rect::from_min_size(rect.min, vec2(rect.width(), chrome::TITLE_BAR_H));
        chrome::title_bar(ctx, ui, title_rect, &self.title_text());

        let ticker_rect = Rect::from_min_size(
            pos2(rect.left(), title_rect.bottom()),
            vec2(rect.width(), chrome::TICKER_H),
        );
        chrome::ticker(ui, ticker_rect, &self.ticker_text(), ctx.input(|i| i.time));

        // The save/cancel footer stays pinned to the bottom edge. The live
        // preview band is a luxury: it only appears when the window is tall
        // enough that the settings themselves keep a usable height.
        let footer_h = 48.0;
        let preview_gap = 16.0;
        let preview_h = 240.0;
        let content_top = ticker_rect.bottom();
        let footer_rect = Rect::from_min_size(
            pos2(rect.left(), rect.bottom() - footer_h),
            vec2(rect.width(), footer_h),
        );
        let room_with_preview =
            footer_rect.top() - content_top - preview_gap - preview_h;
        let show_preview = room_with_preview >= 340.0;
        let body_bottom = if show_preview {
            footer_rect.top() - preview_gap - preview_h
        } else {
            footer_rect.top()
        };

        let body_rect =
            Rect::from_min_max(pos2(rect.left(), content_top), pos2(rect.right(), body_bottom));
        self.body(ui, body_rect);

        if show_preview {
            let preview_row_rect = Rect::from_min_size(
                pos2(rect.left(), body_bottom + preview_gap),
                vec2(rect.width(), preview_h),
            );
            self.preview_row(ui, preview_row_rect);
        }

        self.footer(ui, footer_rect);
    }

    fn body(&mut self, ui: &mut Ui, rect: Rect) {
        // Below the breakpoint the nav sidebar becomes a horizontal chip
        // strip and the decorative buddy/sticker cards sit it out.
        if rect.width() < 720.0 {
            self.body_narrow(ui, rect);
            return;
        }
        let sidebar_w = 236.0;
        let sidebar_rect = Rect::from_min_size(rect.min, vec2(sidebar_w, rect.height()));
        let content_rect = Rect::from_min_max(pos2(sidebar_rect.right(), rect.top()), rect.max);

        ui.painter().rect_filled(sidebar_rect, 0, palette::PINK_BLUSH);
        chrome::dot_field(ui, sidebar_rect, palette::dot_pink(70), 8.0);
        ui.painter().line_segment(
            [
                pos2(sidebar_rect.right() - 1.5, sidebar_rect.top()),
                pos2(sidebar_rect.right() - 1.5, sidebar_rect.bottom()),
            ],
            Stroke::new(3.0, palette::INK),
        );

        ui.scope_builder(
            egui::UiBuilder::new().max_rect(sidebar_rect.shrink(14.0)),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("sidebar-scroll")
                    .show(ui, |ui| self.sidebar(ui));
            },
        );

        ui.painter().rect_filled(content_rect, 0, palette::CREAM);
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(content_rect.shrink2(vec2(20.0, 16.0))),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("content-scroll")
                    .show(ui, |ui| self.tab_content(ui));
            },
        );
    }

    fn body_narrow(&mut self, ui: &mut Ui, rect: Rect) {
        let strip_h = 48.0;
        let strip_rect = Rect::from_min_size(rect.min, vec2(rect.width(), strip_h));
        ui.painter().rect_filled(strip_rect, 0, palette::PINK_BLUSH);
        chrome::dot_field(ui, strip_rect, palette::dot_pink(70), 8.0);
        ui.painter().line_segment(
            [
                pos2(strip_rect.left(), strip_rect.bottom() - 1.5),
                pos2(strip_rect.right(), strip_rect.bottom() - 1.5),
            ],
            Stroke::new(3.0, palette::INK),
        );
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(strip_rect.shrink2(vec2(10.0, 8.0))),
            |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("nav-strip-scroll")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for tab in Tab::ALL {
                                self.nav_chip(ui, tab);
                            }
                        });
                    });
            },
        );

        let content_rect = Rect::from_min_max(pos2(rect.left(), strip_rect.bottom()), rect.max);
        ui.painter().rect_filled(content_rect, 0, palette::CREAM);
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(content_rect.shrink2(vec2(16.0, 12.0))),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("content-scroll")
                    .show(ui, |ui| self.tab_content(ui));
            },
        );
    }

    /// The compact, content-sized cousin of [`Self::nav_button`] for the
    /// narrow-window nav strip.
    fn nav_chip(&mut self, ui: &mut Ui, tab: Tab) {
        let active = self.tab == tab;
        let fill = if active { palette::PINK } else { palette::CREAM };
        let text_color = if active { palette::CREAM } else { palette::INK };
        let (response, _) = theme::card(
            ui,
            fill,
            2.0,
            vec2(2.0, 2.0),
            palette::shadow(255),
            egui::Margin::symmetric(9, 4),
            |ui| {
                ui.label(
                    egui::RichText::new(tab.label())
                        .font(theme::pixel(13.0))
                        .color(text_color),
                );
            },
        );
        let id = ui.id().with("nav-chip").with(tab.label());
        let interact = ui.interact(response.rect, id, egui::Sense::click());
        if interact.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if interact.clicked() {
            self.tab = tab;
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 10.0;

        theme::card(
            ui,
            palette::CREAM,
            2.0,
            vec2(4.0, 4.0),
            palette::shadow(255),
            egui::Margin::ZERO,
            |ui| {
                ui.set_min_width(ui.available_width());
                theme::strip_header(ui, "\u{2606} NAVIGATION \u{2606}", palette::INK, palette::YELLOW, 13.0);
                egui::Frame::new()
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        for tab in Tab::ALL {
                            self.nav_button(ui, tab);
                        }
                    });
            },
        );

        theme::card(
            ui,
            palette::CREAM,
            2.0,
            vec2(4.0, 4.0),
            palette::shadow(255),
            egui::Margin::ZERO,
            |ui| {
                ui.set_min_width(ui.available_width());
                theme::strip_header(ui, "\u{2606} desktop buddy \u{2606}", palette::TEAL, palette::INK, 12.0);
                egui::Frame::new()
                    .inner_margin(egui::Margin::same(7))
                    .show(ui, |ui| {
                        let (box_rect, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 100.0), egui::Sense::hover());
                        ui.painter().rect_filled(box_rect, 0, palette::CREAM);
                        if let Some(tex) = &self.mascot {
                            let fit = contain_rect(box_rect.shrink(10.0), tex.size_vec2());
                            ui.painter().image(
                                tex.id(),
                                fit,
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                        theme::dashed_rect(ui, box_rect, palette::PINK, 2.0, 6.0, 4.0);
                        ui.add_space(6.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new("she reads the screen for you")
                                    .font(theme::pixel(11.0))
                                    .color(palette::TEXT_SOFT),
                            );
                        });
                    });
            },
        );

        theme::card(
            ui,
            palette::INK,
            2.0,
            vec2(4.0, 4.0),
            palette::shadow(100),
            egui::Margin::same(9),
            |ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    ui.horizontal(|ui| {
                        let (dot_rect, _) = ui.allocate_exact_size(vec2(9.0, 9.0), egui::Sense::hover());
                        let t = ui.ctx().input(|i| i.time);
                        let blink_on = (t % 1.1) < 0.65;
                        let color = if self.draft.watch_on_start {
                            palette::GREEN
                        } else {
                            palette::shadow(140)
                        };
                        if blink_on || !self.draft.watch_on_start {
                            ui.painter().circle_filled(dot_rect.center(), 4.5, color);
                        }
                        let label = if self.draft.watch_on_start {
                            "WATCH ON START \u{00b7} ON"
                        } else {
                            "WATCH ON START \u{00b7} OFF"
                        };
                        ui.label(egui::RichText::new(label).font(theme::pixel(12.5)).color(palette::GREEN));
                    });
                    ui.label(
                        egui::RichText::new(format!("provider \u{2500}\u{2500} {}", self.draft.provider.label()))
                            .font(theme::pixel(12.0))
                            .color(palette::TEAL_LIGHT),
                    );
                    ui.label(
                        egui::RichText::new(format!("target \u{2500}\u{2500} {}", self.draft.target_language))
                            .font(theme::pixel(12.0))
                            .color(palette::TEAL_LIGHT),
                    );
                });
            },
        );

        ui.horizontal_wrapped(|ui| {
            sticker(ui, "no AI slop", palette::TEAL_LIGHT, palette::INK);
            sticker(ui, "\u{65e5}\u{672c}\u{8a9e} OK", palette::PINK, palette::CREAM);
        });
    }

    fn nav_button(&mut self, ui: &mut Ui, tab: Tab) {
        let active = self.tab == tab;
        let fill = if active { palette::PINK } else { palette::CREAM };
        let text_color = if active { palette::CREAM } else { palette::INK };
        let (response, _) = theme::card(
            ui,
            fill,
            2.0,
            vec2(2.0, 2.0),
            palette::shadow(255),
            egui::Margin::symmetric(9, 5),
            |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    egui::RichText::new(format!("\u{25b6} {}", tab.label()))
                        .font(theme::pixel(15.0))
                        .color(text_color),
                );
            },
        );
        let id = ui.id().with("nav").with(tab.label());
        let interact = ui.interact(response.rect, id, egui::Sense::click());
        if interact.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if interact.clicked() {
            self.tab = tab;
        }
    }

    fn tab_content(&mut self, ui: &mut Ui) {
        theme::section_title(ui, self.tab.label(), self.tab.caption());
        match self.tab {
            Tab::Provider => self.tab_provider(ui),
            Tab::Translation => self.tab_translation(ui),
            Tab::Subtitle => self.tab_subtitle(ui),
            Tab::Hotkeys => self.tab_hotkeys(ui),
            Tab::Monitor => self.tab_monitor(ui),
            Tab::Glossary => self.tab_glossary(ui),
        }
    }

    fn tab_provider(&mut self, ui: &mut Ui) {
        field_row(ui, "Provider", |ui| {
            let mut selected = self.draft.provider;
            egui::ComboBox::from_id_salt("provider_dropdown")
                .selected_text(selected.label())
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut selected, ProviderKind::OpenAi, ProviderKind::OpenAi.label());
                    ui.selectable_value(
                        &mut selected,
                        ProviderKind::OpenRouter,
                        ProviderKind::OpenRouter.label(),
                    );
                });
            if selected != self.draft.provider {
                self.draft.switch_provider(selected);
                self.key_status = SaveStatus::Idle;
            }
        });

        field_row(ui, "Base URL", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.draft.base_url)
                    .desired_width(360.0)
                    .font(theme::pixel(15.0))
                    .text_color(palette::WHITE),
            );
            theme::ok_badge(ui, self.draft.field_error(DraftField::BaseUrl).is_none());
        });

        field_row(ui, "Model", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.draft.model)
                    .desired_width(360.0)
                    .font(theme::pixel(15.0))
                    .text_color(palette::WHITE),
            );
            theme::ok_badge(ui, self.draft.field_error(DraftField::Model).is_none());
        });

        ui.add_space(6.0);
        let presence = self.key_presence();
        field_row(ui, "API key", |ui| {
            ui.vertical(|ui| {
                match presence {
                    KeyPresence::EnvOverride => banner(
                        ui,
                        palette::YELLOW,
                        &format!("! overridden by {} in the environment", self.draft.provider.env_var()),
                    ),
                    KeyPresence::Keyring => {
                        banner(ui, palette::TEAL_LIGHT, "\u{2713} stored in the OS keychain")
                    }
                    KeyPresence::Missing => banner(ui, palette::PINK_PALE, "not set"),
                }
                ui.add_space(6.0);
                // The buttons need ~260px; the field flexes into what's left
                // so a narrow window doesn't push them past the edge.
                let stacked = ui.available_width() < 560.0;
                let field_w = if stacked {
                    ui.available_width() - 24.0
                } else {
                    (ui.available_width() - 285.0).clamp(140.0, 300.0)
                };
                let key_field = |ui: &mut Ui, key_input: &mut String| {
                    ui.add(
                        egui::TextEdit::singleline(key_input)
                            .password(true)
                            .hint_text(egui::RichText::new("paste API key").color(palette::WHITE.gamma_multiply(0.5)))
                            .desired_width(field_w)
                            .font(theme::pixel(15.0))
                            .text_color(palette::WHITE),
                    );
                };
                let mut save = false;
                let mut clear = false;
                let buttons = |ui: &mut Ui, save: &mut bool, clear: &mut bool| {
                    if theme::button(ui, "\u{2665} store in keychain", palette::PINK, palette::PINK_HOT, palette::CREAM)
                        .clicked()
                    {
                        *save = true;
                    }
                    if theme::button(ui, "clear", palette::LAVENDER, palette::LAVENDER_HOVER, palette::INK).clicked() {
                        *clear = true;
                    }
                };
                if stacked {
                    key_field(ui, &mut self.key_input);
                    ui.add_space(6.0);
                    ui.horizontal(|ui| buttons(ui, &mut save, &mut clear));
                } else {
                    ui.horizontal(|ui| {
                        key_field(ui, &mut self.key_input);
                        buttons(ui, &mut save, &mut clear);
                    });
                }
                if save {
                    self.save_key();
                }
                if clear {
                    self.clear_key();
                }
                status_line(ui, &self.key_status);
            });
        });

        ui.add_space(6.0);
        theme::card(
            ui,
            palette::TEAL_PALE,
            2.0,
            vec2(4.0, 4.0),
            palette::shadow(255),
            egui::Margin::symmetric(13, 11),
            |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    egui::RichText::new(
                        "\u{1f512} Keys live in the OS keychain \u{2014} macOS Keychain, Windows \
                         Credential Manager, Secret Service \u{2014} never in the settings file. \
                         The environment variable always wins when set.",
                    )
                    .font(theme::rounded(14.0))
                    .color(palette::TEXT_BODY),
                );
            },
        );
    }

    fn tab_translation(&mut self, ui: &mut Ui) {
        field_row(ui, "Source", |ui| {
            egui::ComboBox::from_id_salt("source_language_dropdown")
                .selected_text(self.draft.source_language.clone())
                .show_ui(ui, |ui| {
                    for code in SOURCE_LANGUAGES {
                        ui.selectable_value(&mut self.draft.source_language, (*code).to_owned(), *code);
                    }
                });
            ui.add(
                egui::TextEdit::singleline(&mut self.draft.source_language)
                    .desired_width(90.0)
                    .font(theme::pixel(15.0))
                    .text_color(palette::WHITE),
            );
            theme::ok_badge(ui, self.draft.field_error(DraftField::SourceLanguage).is_none());
        });

        field_row(ui, "Target language(s)", |ui| {
            egui::ComboBox::from_id_salt("target_dropdown")
                .selected_text(self.draft.target_language.clone())
                .show_ui(ui, |ui| {
                    for code in TARGET_LANGUAGES {
                        ui.selectable_value(&mut self.draft.target_language, (*code).to_owned(), *code);
                    }
                });
            ui.add(
                egui::TextEdit::singleline(&mut self.draft.target_language)
                    .desired_width(150.0)
                    .hint_text(egui::RichText::new("en,ru").color(palette::WHITE.gamma_multiply(0.5)))
                    .font(theme::pixel(15.0))
                    .text_color(palette::WHITE),
            );
            theme::ok_badge(ui, self.draft.field_error(DraftField::TargetLanguage).is_none());
        });

        field_row(ui, "Add target", |ui| {
            for code in QUICK_ADD_TARGETS {
                if theme::button_sized(
                    ui,
                    &format!("\u{ff0b} {code}"),
                    13.0,
                    palette::PINK_PALE,
                    palette::PINK,
                    palette::INK,
                    vec2(2.0, 2.0),
                )
                .clicked()
                {
                    add_target_language(&mut self.draft.target_language, code);
                }
            }
        });

        ui.add_space(6.0);
        if theme::toggle_row(ui, self.draft.game_context_enabled, "tell the AI which game / app is focused") {
            self.draft.game_context_enabled = !self.draft.game_context_enabled;
        }
    }

    fn tab_subtitle(&mut self, ui: &mut Ui) {
        field_row(ui, "Reveal speed", |ui| {
            egui::ComboBox::from_id_salt("reveal_speed_dropdown")
                .selected_text(speed_label(self.draft.reveal_speed))
                .show_ui(ui, |ui| {
                    for speed in [
                        TypewriterSpeed::Slow,
                        TypewriterSpeed::Normal,
                        TypewriterSpeed::Fast,
                        TypewriterSpeed::Immediate,
                    ] {
                        ui.selectable_value(&mut self.draft.reveal_speed, speed, speed_label(speed));
                    }
                });
        });

        field_row(ui, "Watch interval", |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.draft.watch_interval_ms)
                    .desired_width(110.0)
                    .font(theme::pixel(15.0))
                    .text_color(palette::WHITE),
            );
            ui.label(egui::RichText::new("ms").font(theme::pixel(14.0)).color(palette::TEXT_LABEL));
            theme::ok_badge(ui, self.draft.field_error(DraftField::WatchIntervalMs).is_none());
        });

        ui.add_space(6.0);
        if theme::toggle_row(ui, self.draft.show_original, "show the original text under the translation") {
            self.draft.show_original = !self.draft.show_original;
        }
        if theme::toggle_row(ui, self.draft.watch_on_start, "start watching the screen immediately") {
            self.draft.watch_on_start = !self.draft.watch_on_start;
        }
        if theme::toggle_row(ui, self.draft.auto_hide, "hide the subtitle when the dialogue leaves the screen") {
            self.draft.auto_hide = !self.draft.auto_hide;
        }
    }

    fn tab_hotkeys(&mut self, ui: &mut Ui) {
        hotkey_row(ui, "Translate now", &mut self.draft.translate_hotkey);
        hotkey_row(ui, "Toggle watching", &mut self.draft.toggle_watch_hotkey);
        hotkey_row(ui, "Dismiss subtitle", &mut self.draft.dismiss_hotkey);
        hotkey_row(ui, "Cycle reveal speed", &mut self.draft.cycle_speed_hotkey);
        ui.add_space(2.0);
        theme::card(
            ui,
            palette::TEAL_PALE,
            2.0,
            vec2(4.0, 4.0),
            palette::shadow(255),
            egui::Margin::symmetric(11, 10),
            |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    egui::RichText::new(
                        "Type a combo like \u{201c}Cmd+Shift+T\u{201d}; the badge turns to \u{201c}!\u{201d} on a bad combo.",
                    )
                    .font(theme::rounded(13.0))
                    .color(palette::TEXT_BODY),
                );
            },
        );
    }

    fn tab_monitor(&mut self, ui: &mut Ui) {
        field_row(ui, "Capture on", |ui| {
            egui::ComboBox::from_id_salt("monitor_dropdown")
                .selected_text(monitor_selection_label(&self.draft.monitor, &self.available_monitors))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.draft.monitor, MonitorSelection::Primary, "Primary (auto)");
                    for (i, m) in self.available_monitors.iter().enumerate() {
                        let label = monitor_entry_label(i, m);
                        let selection = match MonitorName::new(m.name().as_str()) {
                            Ok(name) => MonitorSelection::ByName(name),
                            Err(_) => MonitorSelection::ByIndex(i as u32),
                        };
                        ui.selectable_value(&mut self.draft.monitor, selection, label);
                    }
                });
        });

        if self.available_monitors.is_empty() {
            ui.label(
                egui::RichText::new("No monitors detected \u{2014} leaving Primary as a safe default.")
                    .font(theme::rounded(13.0))
                    .color(palette::TEXT_MUTED),
            );
        }

        ui.add_space(6.0);
        theme::card(
            ui,
            palette::TEAL_PALE,
            2.0,
            vec2(4.0, 4.0),
            palette::shadow(255),
            egui::Margin::symmetric(11, 10),
            |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    egui::RichText::new(format!(
                        "\u{2606} monitors detected \u{2500}\u{2500} {}",
                        self.available_monitors.len()
                    ))
                    .font(theme::pixel(13.0))
                    .color(palette::INK),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "selected \u{2500}\u{2500} {}",
                        monitor_selection_label(&self.draft.monitor, &self.available_monitors)
                    ))
                    .font(theme::rounded(13.0))
                    .color(palette::TEXT_BODY),
                );
            },
        );
    }

    fn tab_glossary(&mut self, ui: &mut Ui) {
        theme::card(
            ui,
            palette::TEAL_PALE,
            2.0,
            vec2(4.0, 4.0),
            palette::shadow(255),
            egui::Margin::symmetric(11, 11),
            |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    egui::RichText::new(
                        "Personal translation memory. Source terms go to the AI with their required \
                         translations \u{2014} useful for proper nouns: \u{30ca}\u{30eb}\u{30c8} stays \
                         \u{201c}Naruto\u{201d}, not \u{201c}whirlpool\u{201d}.",
                    )
                    .font(theme::rounded(14.0))
                    .color(palette::TEXT_BODY),
                );
            },
        );

        ui.add_space(10.0);
        if theme::toggle_row(ui, self.glossary_draft.enabled, "glossary enabled") {
            self.glossary_draft.enabled = !self.glossary_draft.enabled;
        }
        ui.add_space(10.0);

        theme::card(
            ui,
            palette::CREAM,
            2.0,
            vec2(4.0, 4.0),
            palette::shadow(255),
            egui::Margin::ZERO,
            |ui| {
                ui.set_min_width(ui.available_width());
                egui::Frame::new()
                    .fill(palette::INK)
                    .inner_margin(egui::Margin::symmetric(9, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [200.0, 0.0],
                                egui::Label::new(
                                    egui::RichText::new("source \u{65e5}\u{672c}\u{8a9e}")
                                        .font(theme::pixel(13.0))
                                        .color(palette::YELLOW),
                                ),
                            );
                            ui.add_sized(
                                [200.0, 0.0],
                                egui::Label::new(
                                    egui::RichText::new("must become")
                                        .font(theme::pixel(13.0))
                                        .color(palette::YELLOW),
                                ),
                            );
                            ui.label(
                                egui::RichText::new("notes")
                                    .font(theme::pixel(13.0))
                                    .color(palette::YELLOW),
                            );
                        });
                    });

                let mut to_remove = None;
                for (index, entry) in self.glossary_draft.entries.iter_mut().enumerate() {
                    egui::Frame::new()
                        .fill(palette::WHITE)
                        .inner_margin(egui::Margin::symmetric(9, 6))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [190.0, 0.0],
                                    egui::TextEdit::singleline(&mut entry.source)
                                        .hint_text(egui::RichText::new("source").color(palette::WHITE.gamma_multiply(0.5)))
                                        .font(theme::pixel(14.0))
                                        .text_color(palette::WHITE),
                                );
                                ui.add_sized(
                                    [190.0, 0.0],
                                    egui::TextEdit::singleline(&mut entry.target)
                                        .hint_text(egui::RichText::new("target").color(palette::WHITE.gamma_multiply(0.5)))
                                        .font(theme::pixel(14.0))
                                        .text_color(palette::WHITE),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut entry.notes)
                                        .hint_text(egui::RichText::new("notes (optional)").color(palette::WHITE.gamma_multiply(0.5)))
                                        .font(theme::pixel(14.0))
                                        .text_color(palette::WHITE),
                                );
                                if theme::button_sized(
                                    ui,
                                    "\u{00d7}",
                                    15.0,
                                    palette::PINK_PALE,
                                    palette::PINK,
                                    palette::INK,
                                    egui::Vec2::ZERO,
                                )
                                .clicked()
                                {
                                    to_remove = Some(index);
                                }
                            });
                            let notes = if entry.notes.trim().is_empty() {
                                None
                            } else {
                                Some(entry.notes.as_str())
                            };
                            if let Err(err) =
                                crate::domain::glossary::GlossaryEntry::new(&entry.source, &entry.target, notes)
                            {
                                ui.label(
                                    egui::RichText::new(format!("! {err}"))
                                        .font(theme::pixel(12.0))
                                        .color(palette::PINK_HOT),
                                );
                            }
                        });
                    ui.painter().hline(
                        ui.min_rect().x_range(),
                        ui.min_rect().bottom(),
                        Stroke::new(2.0, palette::INK),
                    );
                }
                if let Some(index) = to_remove {
                    self.glossary_draft.remove(index);
                }
            },
        );

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if theme::button(ui, "\u{ff0b} add entry", palette::PINK, palette::PINK_HOT, palette::CREAM).clicked() {
                self.glossary_draft.push_blank();
            }
            if theme::button(ui, "save glossary", palette::TEAL_LIGHT, palette::TEAL_BRIGHT, palette::INK)
                .clicked()
            {
                self.try_save_glossary();
            }
        });
        status_line(ui, &self.glossary_save_status);
    }

    fn footer(&mut self, ui: &mut Ui, rect: Rect) {
        ui.painter().rect_filled(rect, 0, palette::PINK_BLUSH);
        chrome::dot_field(ui, rect, palette::dot_pink(70), 8.0);
        ui.painter().line_segment(
            [pos2(rect.left(), rect.top() + 1.5), pos2(rect.right(), rect.top() + 1.5)],
            Stroke::new(3.0, palette::INK),
        );

        ui.scope_builder(
            egui::UiBuilder::new().max_rect(rect.shrink2(vec2(16.0, 9.0))),
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 11.0;
                    if theme::button_sized(ui, "\u{2606} save", 17.0, palette::GREEN, palette::GREEN_HOVER, palette::INK, vec2(4.0, 4.0))
                        .clicked()
                    {
                        self.try_save();
                    }
                    if theme::button_sized(ui, "cancel", 17.0, palette::LAVENDER, palette::LAVENDER_HOVER, palette::INK, vec2(4.0, 4.0))
                        .clicked()
                    {
                        self.pending_close = CloseRequest::Confirmed;
                    }
                    if theme::button_sized(
                        ui,
                        "restore defaults",
                        17.0,
                        palette::CREAM,
                        palette::YELLOW,
                        palette::INK,
                        vec2(4.0, 4.0),
                    )
                    .clicked()
                    {
                        self.show_restore_confirm = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (text, color) = save_note(&self.save_status);
                        ui.label(egui::RichText::new(text).font(theme::pixel(13.0)).color(color));
                    });
                });
            },
        );
    }

    fn preview_row(&mut self, ui: &mut Ui, rect: Rect) {
        // Narrow windows give the whole band to the overlay preview; the
        // stats card returns when there's room for both.
        if rect.width() < 640.0 {
            self.preview_panel(ui, rect);
            return;
        }
        let gap = 18.0;
        let stats_w = 250.0;
        let preview_rect = Rect::from_min_size(rect.min, vec2(rect.width() - stats_w - gap, rect.height()));
        let stats_rect = Rect::from_min_size(pos2(preview_rect.right() + gap, rect.top()), vec2(stats_w, rect.height()));

        self.preview_panel(ui, preview_rect);
        self.stats_panel(ui, stats_rect);
    }

    fn preview_panel(&mut self, ui: &mut Ui, rect: Rect) {
        theme::paint_shadow(ui, rect, vec2(9.0, 9.0), palette::shadow(140));
        theme::paint_panel(ui, rect, palette::INK, 3.0);

        let header_h = 34.0;
        let header_rect = Rect::from_min_size(rect.min, vec2(rect.width(), header_h));
        chrome::gradient_v(
            ui,
            header_rect,
            &[(0.0, palette::PINK_LIGHT), (0.6, palette::PINK), (1.0, palette::PINK_DEEP)],
        );
        ui.painter().line_segment(
            [
                pos2(header_rect.left(), header_rect.bottom() - 1.5),
                pos2(header_rect.right(), header_rect.bottom() - 1.5),
            ],
            Stroke::new(3.0, palette::INK),
        );
        ui.painter().text(
            pos2(header_rect.left() + 9.0, header_rect.center().y),
            egui::Align2::LEFT_CENTER,
            "\u{2606} overlay preview \u{2500}\u{2500} live",
            theme::pixel(15.0),
            palette::INK,
        );

        let close_rect = Rect::from_min_size(
            pos2(header_rect.right() - 9.0 - 22.0, header_rect.center().y - 9.5),
            vec2(22.0, 19.0),
        );
        let close_id = ui.id().with("preview-close");
        let close_resp = ui.interact(close_rect, close_id, egui::Sense::click());
        ui.painter()
            .rect(close_rect, 0, palette::CREAM, Stroke::new(2.0, palette::INK), StrokeKind::Inside);
        ui.painter().text(
            close_rect.center(),
            egui::Align2::CENTER_CENTER,
            "\u{00d7}",
            theme::pixel(11.0),
            palette::INK,
        );
        if close_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if close_resp.clicked() {
            self.show_preview = !self.show_preview;
        }

        let body_rect = Rect::from_min_max(pos2(rect.left(), header_rect.bottom()), rect.max);
        if !self.show_preview {
            ui.painter().text(
                body_rect.center(),
                egui::Align2::CENTER_CENTER,
                "preview hidden \u{2014} click \u{00d7} to show",
                theme::rounded(13.0),
                palette::TEAL_LIGHT,
            );
            return;
        }

        ui.painter()
            .rect_filled(body_rect.shrink(3.0), 0, Color32::from_rgb(0x2A, 0x1B, 0x45));

        let (ja, en, revealed) = self.preview.current();
        let visible: String = en.chars().take(revealed).collect();
        let card_w = (body_rect.width() * 0.86).min(560.0);

        ui.scope_builder(
            egui::UiBuilder::new().max_rect(Rect::from_min_size(
                pos2(body_rect.center().x - card_w / 2.0, body_rect.top() + 10.0),
                vec2(card_w, body_rect.height() - 26.0),
            )),
            |ui| {
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                    let badge = format!(
                        "{} \u{2192} {} \u{00b7} {}ms/char",
                        self.draft.source_language,
                        first_target(&self.draft.target_language),
                        self.draft.reveal_speed.ms_per_char()
                    );
                    egui::Frame::new()
                        .fill(palette::TEAL)
                        .stroke(Stroke::new(2.0, palette::INK))
                        .inner_margin(egui::Margin::symmetric(7, 2))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(badge).font(theme::pixel(11.0)).color(palette::INK));
                        });
                    ui.add_space(7.0);
                    theme::card(
                        ui,
                        palette::CREAM,
                        3.0,
                        vec2(5.0, 5.0),
                        palette::shadow(150),
                        egui::Margin::symmetric(16, 11),
                        |ui| {
                            ui.vertical(|ui| {
                                let t = ui.ctx().input(|i| i.time);
                                let cursor = if (t % 1.6) < 0.8 { "\u{258c}" } else { "" };
                                ui.label(
                                    egui::RichText::new(format!("{visible}{cursor}"))
                                        .font(theme::rounded_bold(20.0))
                                        .color(palette::INK),
                                );
                                if self.draft.show_original {
                                    ui.label(
                                        egui::RichText::new(ja).font(theme::pixel(14.0)).color(palette::TEXT_MUTED),
                                    );
                                }
                            });
                        },
                    );
                });
            },
        );
    }

    fn stats_panel(&mut self, ui: &mut Ui, rect: Rect) {
        theme::paint_shadow(ui, rect, vec2(9.0, 9.0), palette::shadow(140));
        theme::paint_panel(ui, rect, palette::CREAM, 3.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink(13.0)), |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.label(egui::RichText::new("\u{2606} summary \u{2606}").font(theme::pixel(15.0)).color(palette::INK));
                ui.separator();
                ui.label(
                    egui::RichText::new(format!("provider \u{2500}\u{2500} {}", self.draft.provider.label()))
                        .font(theme::rounded(13.0))
                        .color(palette::TEXT_LABEL),
                );
                ui.label(
                    egui::RichText::new(format!("model \u{2500}\u{2500} {}", self.draft.model))
                        .font(theme::rounded(13.0))
                        .color(palette::TEXT_LABEL),
                );
                ui.label(
                    egui::RichText::new(format!("target \u{2500}\u{2500} {}", self.draft.target_language))
                        .font(theme::rounded(13.0))
                        .color(palette::TEXT_LABEL),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "glossary \u{2500}\u{2500} {} entries",
                        self.glossary_draft.entries.len()
                    ))
                    .font(theme::rounded(13.0))
                    .color(palette::TEXT_LABEL),
                );

                ui.add_space(2.0);
                theme::card(
                    ui,
                    palette::TEAL_PALE,
                    2.0,
                    vec2(3.0, 3.0),
                    palette::shadow(200),
                    egui::Margin::symmetric(8, 7),
                    |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(
                            egui::RichText::new(format!(
                                "tip: press {} to translate now.",
                                self.draft.translate_hotkey
                            ))
                            .font(theme::pixel(11.5))
                            .color(palette::TEXT_BODY),
                        );
                    },
                );

                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(format!("kotoba \u{00a9} v{}", env!("CARGO_PKG_VERSION")))
                            .font(theme::pixel(11.0))
                            .color(palette::TEXT_MUTED),
                    );
                });
            });
        });
    }

    fn restore_confirm_dialog(&mut self, ctx: &egui::Context) {
        let mut do_restore = false;
        let mut close_dialog = false;
        egui::Window::new("Restore defaults?")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Reset every field to the built-in defaults. Unsaved edits will be lost. Continue?",
                    )
                    .font(theme::rounded(14.0)),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if theme::button(ui, "Yes, restore", palette::PINK, palette::PINK_HOT, palette::CREAM).clicked() {
                        do_restore = true;
                    }
                    if theme::button(ui, "No, keep edits", palette::LAVENDER, palette::LAVENDER_HOVER, palette::INK)
                        .clicked()
                    {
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

fn field_row(ui: &mut Ui, label: &str, add_contents: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        theme::field_label(ui, label);
        add_contents(ui);
    });
    ui.add_space(5.0);
}

fn hotkey_row(ui: &mut Ui, label: &str, value: &mut String) {
    field_row(ui, label, |ui| {
        ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(220.0)
                .font(theme::pixel(15.0))
                .text_color(palette::WHITE),
        );
        let ok = crate::domain::hotkey::HotkeyCombo::parse(value).is_ok();
        theme::ok_badge(ui, ok);
    });
    let y = ui.cursor().top();
    let x1 = ui.max_rect().right();
    theme::dotted_hline(ui, y, ui.min_rect().left(), x1, palette::LAVENDER_LINE, 2.0, 3.0);
    ui.add_space(5.0);
}

fn banner(ui: &mut Ui, bg: Color32, text: &str) {
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(2.0, palette::INK))
        .inner_margin(egui::Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).font(theme::pixel(13.0)).color(palette::INK));
        });
}

fn status_line(ui: &mut Ui, status: &SaveStatus) {
    match status {
        SaveStatus::Idle => {}
        SaveStatus::Ok(msg) => {
            ui.label(egui::RichText::new(msg).font(theme::pixel(13.0)).color(palette::TEAL_DARK));
        }
        SaveStatus::Err(msg) => {
            ui.label(egui::RichText::new(format!("! {msg}")).font(theme::pixel(13.0)).color(palette::PINK_HOT));
        }
    }
}

fn save_note(status: &SaveStatus) -> (String, Color32) {
    match status {
        SaveStatus::Idle => ("nothing to save yet \u{266a}".to_owned(), palette::TEXT_LABEL),
        SaveStatus::Ok(msg) => (msg.clone(), palette::TEAL_DARK),
        SaveStatus::Err(msg) => (format!("! {msg}"), palette::PINK_HOT),
    }
}

fn sticker(ui: &mut Ui, text: &str, bg: Color32, fg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(2.0, palette::INK))
        .inner_margin(egui::Margin::symmetric(6, 3))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).font(theme::pixel(10.5)).color(fg));
        });
}

fn add_target_language(current: &mut String, code: &str) {
    let exists = current.split(',').any(|c| c.trim().eq_ignore_ascii_case(code));
    if exists {
        return;
    }
    if current.trim().is_empty() {
        *current = code.to_owned();
    } else {
        current.push(',');
        current.push_str(code);
    }
}

fn first_target(targets: &str) -> String {
    targets
        .split(',')
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or(targets)
        .to_owned()
}

fn contain_rect(bounds: Rect, natural_size: egui::Vec2) -> Rect {
    if natural_size.x <= 0.0 || natural_size.y <= 0.0 {
        return bounds;
    }
    let scale = (bounds.width() / natural_size.x).min(bounds.height() / natural_size.y);
    let size = natural_size * scale;
    Rect::from_center_size(bounds.center(), size)
}

fn speed_label(s: TypewriterSpeed) -> &'static str {
    match s {
        TypewriterSpeed::Slow => "Slow (30 ms/char)",
        TypewriterSpeed::Normal => "Normal (20 ms/char)",
        TypewriterSpeed::Fast => "Fast (10 ms/char)",
        TypewriterSpeed::Immediate => "Immediate",
    }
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
