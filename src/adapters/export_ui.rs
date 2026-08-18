use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use async_trait::async_trait;
use egui::epaint::RectShape;
use egui::{Color32, Rect, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use crate::adapters::apkg_file::ApkgFileExporter;
use crate::adapters::kotoba_ui::chrome;
use crate::adapters::kotoba_ui::theme::{self, palette};
use crate::domain::anki::{AnkiCard, CardDirection, DeckName};
use crate::domain::language::LanguageCode;
use crate::domain::speech::AudioClip;
use crate::domain::subtitle::DialogueText;
use crate::domain::transcript::{LineVerdict, TranscriptEntry};
use crate::domain::usecase::build_anki_cards::build_anki_cards;
use crate::domain::usecase::export_anki::{CardAudio, ExportAnki, ExportAnkiError, ExportReport};
use crate::domain::usecase::revise_transcript::ReviseTranscript;
use crate::ports::card_exporter::{CardExporter, ExportError};
use crate::ports::dialogue_judge::{DialogueJudge, JudgeError};
use crate::ports::speech_synthesizer::{SpeechError, SpeechSynthesizer};
use crate::ports::transcript_store::TranscriptStore;

#[derive(Debug, Clone, thiserror::Error)]
pub enum ExportUiError {
    #[error("transcript load failed: {0}")]
    Load(String),
    #[error("export UI launch failed: {0}")]
    Launch(String),
}

/// Review the session transcript and export selected lines to Anki. Audio is
/// only offered when an OpenAI key resolved — `synthesizer` is `None`
/// otherwise and cards go out silent.
pub fn run_export_ui(
    transcript_store: Arc<dyn TranscriptStore>,
    synthesizer: Option<Arc<dyn SpeechSynthesizer>>,
    judge: Option<Arc<dyn DialogueJudge>>,
    exporter: Arc<dyn CardExporter>,
) -> Result<(), ExportUiError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| ExportUiError::Launch(format!("tokio runtime: {e}")))?;

    let entries = runtime
        .block_on(async { transcript_store.load().await })
        .map_err(|e| ExportUiError::Load(format!("{e}")))?;

    // Deck names for the picker; an unreachable Anki just means an empty
    // list, the user can still type a name or export to a file.
    let known_decks: Vec<String> = runtime
        .block_on(async { exporter.list_decks().await })
        .map(|decks| decks.iter().map(|d| d.as_str().to_owned()).collect())
        .unwrap_or_default();

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 880.0])
            .with_min_inner_size([520.0, 420.0])
            .with_decorations(false)
            .with_title("kotoba - Anki export"),
        ..Default::default()
    };

    eframe::run_native(
        "kotoba-anki-export",
        native_options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            let app = ExportApp::new(
                entries,
                known_decks,
                transcript_store,
                synthesizer,
                judge,
                exporter,
                runtime,
            );
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| ExportUiError::Launch(format!("{e}")))?;
    Ok(())
}

/// Stands in when no OpenAI key resolved; never invoked because the audio
/// toggle is disabled, but the export use case still wants a synthesizer.
struct NoVoice;

#[async_trait]
impl SpeechSynthesizer for NoVoice {
    async fn synthesize(
        &self,
        _text: &DialogueText,
        _language: &LanguageCode,
    ) -> Result<AudioClip, SpeechError> {
        Err(SpeechError::Http(
            "no OpenAI API key available for speech".to_owned(),
        ))
    }
}

enum ExportStatus {
    Idle,
    /// The receiver for the outcome, plus what to say about where the cards
    /// went once it arrives (the .apkg path; empty for a live Anki).
    Running(Receiver<Result<ExportReport, ExportAnkiError>>, String),
    Done(String),
    Failed(String),
}

/// Where the batch goes: straight into a running Anki, or a deck package
/// file to import anywhere later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Destination {
    AnkiConnect,
    ApkgFile,
}

enum ReviseStatus {
    Idle,
    Running(Receiver<Result<Vec<LineVerdict>, JudgeError>>),
    Done,
    Failed(String),
}

/// A pre-flight "how many of these already exist" probe against the live
/// destination. Re-runs whenever the picked cards or deck change; a file
/// destination has nothing to check against and stays `Idle`.
enum DuplicateStatus {
    Idle,
    Running(Receiver<Result<usize, ExportError>>),
    Failed(String),
}

struct ExportApp {
    entries: Vec<TranscriptEntry>,
    selected: Vec<bool>,
    /// Set once AI revision has judged a line `Noise`; independent of the
    /// checkbox so the badge survives the user re-ticking it.
    chrome_flags: Vec<bool>,
    directions: Vec<(CardDirection, bool)>,
    deck: String,
    known_decks: Vec<String>,
    destination: Destination,
    file_path: String,
    with_audio: bool,
    audio_available: bool,
    preview_front: bool,
    transcript_store: Arc<dyn TranscriptStore>,
    synthesizer: Option<Arc<dyn SpeechSynthesizer>>,
    judge: Option<Arc<dyn DialogueJudge>>,
    exporter: Arc<dyn CardExporter>,
    runtime: tokio::runtime::Runtime,
    status: ExportStatus,
    revise_status: ReviseStatus,
    revise_note: String,
    duplicate_status: DuplicateStatus,
    duplicate_count: Option<usize>,
    duplicate_signature: Option<(String, Vec<AnkiCard>)>,
}

fn default_apkg_path() -> String {
    directories::UserDirs::new()
        .and_then(|dirs| dirs.download_dir().map(|p| p.join("kotoba-deck.apkg")))
        .and_then(|p| p.to_str().map(str::to_owned))
        .unwrap_or_else(|| "kotoba-deck.apkg".to_owned())
}

impl ExportApp {
    #[allow(clippy::too_many_arguments)]
    fn new(
        entries: Vec<TranscriptEntry>,
        known_decks: Vec<String>,
        transcript_store: Arc<dyn TranscriptStore>,
        synthesizer: Option<Arc<dyn SpeechSynthesizer>>,
        judge: Option<Arc<dyn DialogueJudge>>,
        exporter: Arc<dyn CardExporter>,
        runtime: tokio::runtime::Runtime,
    ) -> Self {
        let selected = vec![true; entries.len()];
        let chrome_flags = vec![false; entries.len()];
        let directions = direction_pairs(&entries);
        let audio_available = synthesizer.is_some();
        Self {
            entries,
            selected,
            chrome_flags,
            directions,
            deck: "kotoba".to_owned(),
            known_decks,
            destination: Destination::AnkiConnect,
            file_path: default_apkg_path(),
            with_audio: audio_available,
            audio_available,
            preview_front: true,
            transcript_store,
            synthesizer,
            judge,
            exporter,
            runtime,
            status: ExportStatus::Idle,
            revise_status: ReviseStatus::Idle,
            revise_note: String::new(),
            duplicate_status: DuplicateStatus::Idle,
            duplicate_count: None,
            duplicate_signature: None,
        }
    }

    fn start_revision(&mut self, ctx: egui::Context) {
        let Some(judge) = self.judge.as_ref().map(Arc::clone) else {
            return;
        };
        let entries = self.entries.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let outcome = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime.block_on(async { ReviseTranscript::new(judge).run(&entries).await }),
                Err(e) => Err(JudgeError::Http(format!("tokio runtime: {e}"))),
            };
            let _ = tx.send(outcome);
            ctx.request_repaint();
        });
        self.revise_status = ReviseStatus::Running(rx);
    }

    fn poll_revision(&mut self) {
        if let ReviseStatus::Running(rx) = &self.revise_status {
            match rx.try_recv() {
                Ok(Ok(verdicts)) => {
                    let mut unticked = 0;
                    for (index, verdict) in verdicts.iter().enumerate() {
                        let is_chrome = *verdict == LineVerdict::Noise;
                        if let Some(flag) = self.chrome_flags.get_mut(index) {
                            *flag = is_chrome;
                        }
                        if is_chrome
                            && let Some(keep) = self.selected.get_mut(index)
                        {
                            if *keep {
                                unticked += 1;
                            }
                            *keep = false;
                        }
                    }
                    self.revise_note = if unticked == 0 {
                        "✦ every line reads as dialogue".to_owned()
                    } else {
                        format!("✦ {unticked} chrome line(s) unticked")
                    };
                    self.revise_status = ReviseStatus::Done;
                }
                Ok(Err(e)) => self.revise_status = ReviseStatus::Failed(format!("{e}")),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.revise_status = ReviseStatus::Failed("revision thread died".to_owned());
                }
            }
        }
    }

    fn selected_entries(&self) -> Vec<TranscriptEntry> {
        self.entries
            .iter()
            .zip(&self.selected)
            .filter(|(_, keep)| **keep)
            .map(|(entry, _)| entry.clone())
            .collect()
    }

    fn selected_directions(&self) -> Vec<CardDirection> {
        self.directions
            .iter()
            .filter(|(_, on)| *on)
            .map(|(direction, _)| direction.clone())
            .collect()
    }

    fn cards_to_export(&self) -> Vec<AnkiCard> {
        build_anki_cards(&self.selected_entries(), &self.selected_directions())
    }

    /// Re-probes AnkiConnect for duplicates whenever the card set or deck
    /// name changes and nothing is already in flight. A file destination
    /// has no live collection to check, so it never fires.
    fn maybe_check_duplicates(&mut self, ctx: &egui::Context) {
        if self.destination != Destination::AnkiConnect {
            return;
        }
        if matches!(self.duplicate_status, DuplicateStatus::Running(_)) {
            return;
        }
        let cards = self.cards_to_export();
        let signature = (self.deck.clone(), cards.clone());
        if self.duplicate_signature.as_ref() == Some(&signature) {
            return;
        }
        self.duplicate_signature = Some(signature);
        if cards.is_empty() {
            self.duplicate_count = Some(0);
            return;
        }
        let Ok(deck) = DeckName::new(&self.deck) else {
            self.duplicate_count = None;
            return;
        };
        let exporter = Arc::clone(&self.exporter);
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => {
                    runtime.block_on(async { exporter.count_duplicates(&deck, &cards).await })
                }
                Err(e) => Err(ExportError::Unreachable(format!("tokio runtime: {e}"))),
            };
            let _ = tx.send(outcome);
            ctx.request_repaint();
        });
        self.duplicate_status = DuplicateStatus::Running(rx);
    }

    fn poll_duplicates(&mut self) {
        if let DuplicateStatus::Running(rx) = &self.duplicate_status {
            match rx.try_recv() {
                Ok(Ok(count)) => {
                    self.duplicate_count = Some(count);
                    self.duplicate_status = DuplicateStatus::Idle;
                }
                Ok(Err(e)) => self.duplicate_status = DuplicateStatus::Failed(format!("{e}")),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.duplicate_status =
                        DuplicateStatus::Failed("duplicate check thread died".to_owned());
                }
            }
        }
    }

    fn start_export(&mut self, ctx: egui::Context, cards: Vec<AnkiCard>, deck: DeckName) {
        let audio = if self.with_audio {
            CardAudio::FrontVoice
        } else {
            CardAudio::Silent
        };
        let synthesizer = match &self.synthesizer {
            Some(s) => Arc::clone(s),
            None => Arc::new(NoVoice) as Arc<dyn SpeechSynthesizer>,
        };
        let (exporter, where_note): (Arc<dyn CardExporter>, String) = match self.destination {
            Destination::AnkiConnect => (Arc::clone(&self.exporter), String::new()),
            Destination::ApkgFile => (
                Arc::new(ApkgFileExporter::at_path(PathBuf::from(&self.file_path))),
                self.file_path.clone(),
            ),
        };
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let outcome = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime.block_on(async {
                    ExportAnki::new(synthesizer, exporter)
                        .run(&cards, &deck, audio)
                        .await
                }),
                Err(e) => Err(ExportAnkiError::Export(ExportError::Unreachable(format!(
                    "tokio runtime: {e}"
                )))),
            };
            let _ = tx.send(outcome);
            ctx.request_repaint();
        });
        self.status = ExportStatus::Running(rx, where_note);
    }

    fn poll_export(&mut self) {
        if let ExportStatus::Running(rx, where_note) = &self.status {
            match rx.try_recv() {
                Ok(Ok(report)) => {
                    let destination = if where_note.is_empty() {
                        format!("{} already in Anki", report.duplicates)
                    } else {
                        format!("wrote {}", where_note)
                    };
                    self.status = ExportStatus::Done(format!(
                        "★ {} added, {}{} ★",
                        report.added,
                        destination,
                        if report.failed > 0 {
                            format!(", {} refused", report.failed)
                        } else {
                            String::new()
                        }
                    ));
                    self.duplicate_signature = None;
                }
                Ok(Err(e)) => self.status = ExportStatus::Failed(format!("{e}")),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.status = ExportStatus::Failed("export thread died".to_owned());
                }
            }
        }
    }

    fn clear_transcript(&mut self) {
        let store = Arc::clone(&self.transcript_store);
        match self.runtime.block_on(async { store.clear().await }) {
            Ok(()) => {
                self.entries.clear();
                self.selected.clear();
                self.chrome_flags.clear();
                self.directions.clear();
                self.revise_note.clear();
                self.duplicate_signature = None;
                self.duplicate_count = None;
                self.status = ExportStatus::Done("transcript cleared".to_owned());
            }
            Err(e) => self.status = ExportStatus::Failed(format!("clear failed: {e}")),
        }
    }

    fn ticker_text(&self) -> String {
        let dest = match self.destination {
            Destination::AnkiConnect => "add straight to Anki",
            Destination::ApkgFile => "save .apkg file",
        };
        format!(
            "★ session captured ★ {} line(s), {} picked ★ {} direction(s) ★ destination: {dest} ★ voice: {} ★ deck: {} ★  ",
            self.entries.len(),
            self.selected.iter().filter(|s| **s).count(),
            self.directions.iter().filter(|(_, on)| *on).count(),
            if self.with_audio { "on" } else { "off" },
            if self.deck.trim().is_empty() { "—" } else { self.deck.trim() },
        )
    }
}

/// Every ordered pair of the languages this session saw, in first-appearance
/// order — ja,en,ru offers ja→en, ja→ru, en→ja, en→ru, ru→ja, ru→en.
fn direction_pairs(entries: &[TranscriptEntry]) -> Vec<(CardDirection, bool)> {
    let mut languages: Vec<LanguageCode> = Vec::new();
    for entry in entries {
        let source = entry.source_language();
        if entry.subtitle().original().is_some() && !languages.contains(source) {
            languages.push(source.clone());
        }
        for line in entry.subtitle().translations().iter() {
            if !languages.contains(line.language()) {
                languages.push(line.language().clone());
            }
        }
    }
    let mut pairs = Vec::new();
    for front in &languages {
        for back in &languages {
            if let Ok(direction) = CardDirection::new(front.clone(), back.clone()) {
                pairs.push((direction, false));
            }
        }
    }
    pairs
}

/// A stable-ish color per language chip, cycling a small palette by the
/// language's position among those seen this session.
fn lang_chip_color(index: usize) -> Color32 {
    const PALETTE: [Color32; 5] = [
        palette::PINK_PALE,
        palette::TEAL_LIGHT,
        palette::LAVENDER,
        palette::YELLOW,
        palette::TEAL_PALE,
    ];
    PALETTE[index % PALETTE.len()]
}

impl eframe::App for ExportApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        crate::adapters::kotoba_ui::adopt_regular_app_presence();
        let ctx = ui.ctx().clone();
        self.poll_export();
        self.poll_revision();
        self.poll_duplicates();
        self.maybe_check_duplicates(&ctx);

        let screen_rect = ui.max_rect();
        chrome::resize_handles(&ctx, ui, screen_rect);
        self.window(&ctx, ui, screen_rect);
        chrome::crt_overlay(ui, screen_rect);

        let animating = matches!(self.status, ExportStatus::Running(..))
            || matches!(self.revise_status, ReviseStatus::Running(_))
            || matches!(self.duplicate_status, DuplicateStatus::Running(_));
        ctx.request_repaint_after(std::time::Duration::from_millis(if animating {
            80
        } else {
            33
        }));
    }
}

impl ExportApp {
    fn window(&mut self, ctx: &egui::Context, ui: &mut Ui, rect: Rect) {
        theme::paint_panel(ui, rect, palette::CREAM, 3.0);

        let title_rect = Rect::from_min_size(rect.min, vec2(rect.width(), chrome::TITLE_BAR_H));
        chrome::title_bar(
            ctx,
            ui,
            title_rect,
            "kotoba \u{2500}\u{2500} Anki export \u{2606} \u{30ab}\u{30fc}\u{30c9} \u{306b} \u{3059}\u{308b} \u{2606}",
        );

        let ticker_rect = Rect::from_min_size(
            pos2(rect.left(), title_rect.bottom()),
            vec2(rect.width(), chrome::TICKER_H),
        );
        chrome::ticker(ui, ticker_rect, &self.ticker_text(), ctx.input(|i| i.time));

        // The action footer stays pinned to the window's bottom edge; every
        // other section lives on one scrolling page, so any window size can
        // still reach everything.
        let footer_h = 54.0;
        let content_top = ticker_rect.bottom();
        let footer_rect = Rect::from_min_size(
            pos2(rect.left(), rect.bottom() - footer_h),
            vec2(rect.width(), footer_h),
        );
        let body_rect = Rect::from_min_max(
            pos2(rect.left(), content_top),
            pos2(rect.right(), footer_rect.top()),
        );
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(body_rect.shrink2(vec2(18.0, 0.0))),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("export-body-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // The mock caps the page at 1180px and centers it.
                        let page_w = ui.available_width().min(1180.0);
                        let pad = ((ui.available_width() - page_w) / 2.0).max(0.0);
                        ui.horizontal_top(|ui| {
                            ui.add_space(pad);
                            ui.vertical(|ui| {
                                ui.set_width(page_w);
                                self.body(ui);
                                if !self.entries.is_empty() {
                                    ui.add_space(16.0);
                                    self.preview_page_row(ui);
                                }
                                ui.add_space(20.0);
                            });
                        });
                    });
            },
        );

        self.footer(ui, footer_rect);
    }

    fn body(&mut self, ui: &mut Ui) {
        ui.add_space(14.0);

        // Header: title + counts.
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new("\u{25bc} Session review")
                        .font(theme::pixel(26.0))
                        .color(palette::INK),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "{} line(s) this session \u{2500}\u{2500} tick what deserves a card.",
                        self.entries.len()
                    ))
                    .font(theme::rounded(13.5))
                    .color(palette::TEXT_SOFT),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let picked = self.selected.iter().filter(|s| **s).count();
                let dirs = self.directions.iter().filter(|(_, on)| *on).count();
                pill(ui, &format!("{dirs} direction(s)"), palette::TEAL_LIGHT);
                pill(ui, &format!("{picked} / {} lines", self.entries.len()), palette::YELLOW);
            });
        });

        if self.entries.is_empty() {
            ui.add_space(16.0);
            ui.label(
                egui::RichText::new(
                    "No lines in the transcript yet \u{2014} play with kotoba watching, then come back.",
                )
                .font(theme::rounded(14.0))
                .color(palette::TEXT_BODY),
            );
            return;
        }

        ui.add_space(10.0);
        directions_section(ui, &mut self.directions);

        ui.add_space(12.0);
        lines_controls(ui, self);

        ui.add_space(9.0);
        self.lines_box(ui);

        ui.add_space(14.0);
        self.destination_grid(ui);
    }

    fn lines_box(&mut self, ui: &mut Ui) {
        // The list gets roughly a proportional cut of the window rather than
        // a fixed strip, so tall windows show more lines and short ones stay
        // usable — the page scroll covers whatever is left.
        let lines_h = (ui.ctx().content_rect().height() * 0.38).clamp(200.0, 560.0);
        theme::card(
            ui,
            palette::WHITE,
            3.0,
            vec2(5.0, 5.0),
            palette::shadow(255),
            egui::Margin::ZERO,
            |ui| {
                ui.set_min_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .id_salt("lines-scroll")
                    .max_height(lines_h)
                    .show(ui, |ui| {
                        for i in 0..self.entries.len() {
                            self.line_row(ui, i);
                        }
                    });
            },
        );
    }

    fn line_row(&mut self, ui: &mut Ui, index: usize) {
        let Some(entry) = self.entries.get(index) else {
            return;
        };
        let picked = self.selected.get(index).copied().unwrap_or(false);
        let is_chrome = self.chrome_flags.get(index).copied().unwrap_or(false);
        let row_bg = if picked { palette::WHITE } else { Color32::from_rgb(0xF2, 0xEC, 0xF6) };
        let gutter_bg = if picked { palette::PINK_PALE } else { Color32::from_rgb(0xE4, 0xDA, 0xEC) };

        // The gutter's true height depends on how tall the text column
        // wraps to, which is only known after painting it — reserve slots
        // now and back-fill the row/gutter backgrounds once it's known
        // (egui's reserve-then-`set` idiom), rather than guessing a height.
        let row_bg_idx = ui.painter().add(egui::Shape::Noop);
        let gutter_idx = ui.painter().add(egui::Shape::Noop);

        let row_response = egui::Frame::new()
            .fill(Color32::TRANSPARENT)
            .inner_margin(egui::Margin::ZERO)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    ui.add_space(44.0);
                    ui.vertical(|ui| {
                        ui.set_min_width(ui.available_width() - 13.0);
                        ui.add_space(11.0);
                        ui.horizontal(|ui| {
                            if let Some(speaker) = entry.subtitle().speaker() {
                                chip(ui, speaker.as_str(), palette::TEAL, palette::INK, 13.0);
                            }
                            if is_chrome {
                                chip(ui, "! looks like UI chrome", palette::YELLOW, palette::INK, 11.0);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    egui::RichText::new(format!("#{:02}", index + 1))
                                        .font(theme::pixel(11.0))
                                        .color(Color32::from_rgb(0x9C, 0x82, 0xAE)),
                                );
                            });
                        });
                        ui.add_space(6.0);

                        let mut lang_index = 0usize;
                        if let Some(original) = entry.subtitle().original() {
                            language_line(
                                ui,
                                entry.source_language().as_str(),
                                original.as_str(),
                                true,
                                lang_chip_color(lang_index),
                            );
                            lang_index += 1;
                            ui.add_space(6.0);
                        }
                        for line in entry.subtitle().translations().iter() {
                            language_line(
                                ui,
                                line.language().as_str(),
                                line.text().as_str(),
                                false,
                                lang_chip_color(lang_index),
                            );
                            lang_index += 1;
                            ui.add_space(6.0);
                        }
                        ui.add_space(3.0);
                    });
                });
            })
            .response;

        let row_rect = row_response.rect;
        let gutter_rect = Rect::from_min_size(row_rect.min, vec2(44.0, row_rect.height()));

        ui.painter().set(row_bg_idx, RectShape::filled(row_rect, 0, row_bg));
        let gutter_mesh = vec![
            egui::Shape::rect_filled(gutter_rect, 0, gutter_bg),
            egui::Shape::line_segment(
                [
                    pos2(gutter_rect.right() - 1.0, gutter_rect.top()),
                    pos2(gutter_rect.right() - 1.0, gutter_rect.bottom()),
                ],
                Stroke::new(2.0, palette::INK),
            ),
        ];
        ui.painter().set(gutter_idx, egui::Shape::Vec(gutter_mesh));

        let mark_rect = Rect::from_min_size(pos2(gutter_rect.center().x - 11.0, gutter_rect.top() + 13.0), vec2(22.0, 22.0));
        ui.painter().rect(mark_rect, 0, palette::WHITE, Stroke::new(2.0, palette::INK), StrokeKind::Inside);
        if picked {
            ui.painter().text(
                mark_rect.center(),
                egui::Align2::CENTER_CENTER,
                "\u{2714}",
                theme::pixel(15.0),
                palette::PINK_HOT,
            );
        }

        ui.painter().line_segment(
            [pos2(row_rect.left(), row_rect.bottom()), pos2(row_rect.right(), row_rect.bottom())],
            Stroke::new(2.0, Color32::from_rgb(0xC9, 0xB4, 0xDA)),
        );

        let id = ui.id().with(("line-toggle", index));
        let interact = ui.interact(gutter_rect, id, egui::Sense::click());
        if interact.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if interact.clicked()
            && let Some(keep) = self.selected.get_mut(index)
        {
            *keep = !*keep;
        }
    }

    fn destination_grid(&mut self, ui: &mut Ui) {
        // The mock's `1fr / 300px` grid; below the breakpoint the summary
        // card drops under the controls instead of squeezing them.
        if ui.available_width() < 760.0 {
            self.destination_controls(ui);
            ui.add_space(12.0);
            self.ships_card(ui, true);
            return;
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            ui.vertical(|ui| {
                ui.set_width(ui.available_width() - 316.0);
                self.destination_controls(ui);
            });
            self.ships_card(ui, false);
        });
    }

    fn destination_controls(&mut self, ui: &mut Ui) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 11.0;

            ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Destination").font(theme::pixel(16.0)).color(palette::INK));
                    if radio_pill(ui, self.destination == Destination::AnkiConnect, "add straight to Anki")
                        .clicked()
                    {
                        self.destination = Destination::AnkiConnect;
                        self.duplicate_signature = None;
                    }
                    if radio_pill(ui, self.destination == Destination::ApkgFile, "save .apkg file").clicked()
                    {
                        self.destination = Destination::ApkgFile;
                    }
                });

                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Deck").font(theme::pixel(16.0)).color(palette::INK));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.deck)
                            .desired_width(200.0)
                            .font(theme::pixel(15.0))
                            .text_color(palette::WHITE),
                    );
                    if self.destination == Destination::AnkiConnect && !self.known_decks.is_empty() {
                        let mut pick: Option<usize> = None;
                        egui::ComboBox::from_id_salt("known_decks")
                            .selected_text("your decks\u{2026}")
                            .show_ui(ui, |ui| {
                                for (i, name) in self.known_decks.iter().enumerate() {
                                    if ui.selectable_label(self.deck == *name, name).clicked() {
                                        pick = Some(i);
                                    }
                                }
                            });
                        if let Some(i) = pick
                            && let Some(name) = self.known_decks.get(i)
                        {
                            self.deck = name.clone();
                        }
                    }
                    if self.destination == Destination::ApkgFile {
                        ui.label(egui::RichText::new("File").font(theme::pixel(15.0)).color(palette::TEXT_LABEL));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.file_path)
                                .desired_width(240.0)
                                .font(theme::pixel(14.0))
                                .text_color(palette::WHITE),
                        );
                    }
                });

                ui.add_enabled_ui(self.audio_available, |ui| {
                    let clicked = theme::toggle_row(ui, self.with_audio, "voice the front of each card \u{266a}");
                    if clicked && self.audio_available {
                        self.with_audio = !self.with_audio;
                    }
                });
                if !self.audio_available {
                    ui.label(
                        egui::RichText::new(
                            "no OpenAI API key found \u{2014} set OPENAI_API_KEY or store one with `kotoba --set-api-key`",
                        )
                        .font(theme::rounded(11.5))
                        .color(palette::TEXT_MUTED),
                    );
                }
            });

    }

    fn ships_card(&mut self, ui: &mut Ui, full_width: bool) {
        let cards = self.cards_to_export();
        let min_w = if full_width {
            (ui.available_width() - 8.0).max(200.0)
        } else {
            300.0
        };
        theme::card(
            ui,
            palette::INK,
            2.0,
            vec2(4.0, 4.0),
            palette::shadow(115),
            egui::Margin::same(11),
            |ui| {
                ui.set_min_width(min_w);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    ui.label(
                        egui::RichText::new("\u{2606} WHAT SHIPS \u{2606}")
                            .font(theme::pixel(13.0))
                            .color(palette::YELLOW),
                    );
                    ui.label(
                        egui::RichText::new(format!("{} cards", cards.len()))
                            .font(theme::pixel(26.0))
                            .color(palette::GREEN),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "{} lines \u{00d7} {} directions",
                            self.selected.iter().filter(|s| **s).count(),
                            self.directions.iter().filter(|(_, on)| *on).count(),
                        ))
                        .font(theme::pixel(12.0))
                        .color(palette::TEAL_LIGHT),
                    );
                    let audio_note = if self.with_audio {
                        format!("+ {} TTS clip(s)", cards.len())
                    } else {
                        "no audio".to_owned()
                    };
                    ui.label(egui::RichText::new(audio_note).font(theme::pixel(12.0)).color(palette::TEAL_LIGHT));
                });
            },
        );
    }

    fn footer(&mut self, ui: &mut Ui, rect: Rect) {
        ui.painter().rect_filled(rect, 0, palette::PINK_BLUSH);
        chrome::dot_field(ui, rect, palette::dot_pink(70), 8.0);
        ui.painter().line_segment(
            [pos2(rect.left(), rect.top() + 1.5), pos2(rect.right(), rect.top() + 1.5)],
            Stroke::new(3.0, palette::INK),
        );

        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(16.0, 9.0))), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 11.0;

                let cards = self.cards_to_export();
                let deck = DeckName::new(&self.deck);
                let running = matches!(self.status, ExportStatus::Running(..));
                let destination_ok = match self.destination {
                    Destination::AnkiConnect => true,
                    Destination::ApkgFile => !self.file_path.trim().is_empty(),
                };
                let ready = !cards.is_empty() && deck.is_ok() && destination_ok && !running;
                let (fill, hover) = if ready {
                    (palette::GREEN, palette::GREEN_HOVER)
                } else {
                    (Color32::from_rgb(0xDD, 0xD3, 0xE6), Color32::from_rgb(0xDD, 0xD3, 0xE6))
                };
                let label = format!("\u{2606} export {} card(s)", cards.len());
                if theme::button_sized(ui, &label, 17.0, fill, hover, palette::INK, vec2(4.0, 4.0)).clicked()
                    && ready
                    && let Ok(deck) = deck
                {
                    let ctx = ui.ctx().clone();
                    self.start_export(ctx, cards, deck);
                }
                if running {
                    ui.spinner();
                }
                if theme::button_sized(
                    ui,
                    "clear transcript",
                    17.0,
                    palette::LAVENDER,
                    palette::LAVENDER_HOVER,
                    palette::INK,
                    vec2(4.0, 4.0),
                )
                .clicked()
                    && !self.entries.is_empty()
                    && !running
                {
                    self.clear_transcript();
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (text, color) = match &self.status {
                        ExportStatus::Idle => ("ready \u{266a}".to_owned(), palette::TEXT_LABEL),
                        ExportStatus::Running(_, where_note) => (
                            if where_note.is_empty() {
                                "exporting \u{2014} Anki must stay open\u{2026}".to_owned()
                            } else {
                                "writing the deck package\u{2026}".to_owned()
                            },
                            palette::TEXT_LABEL,
                        ),
                        ExportStatus::Done(message) => (message.clone(), palette::TEAL_DARK),
                        ExportStatus::Failed(message) => (format!("! {message}"), palette::PINK_HOT),
                    };
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(text).font(theme::pixel(13.0)).color(color),
                        )
                        .truncate(),
                    );
                });
            });
        });
    }

    /// The preview + session-stats cards, flowing with the page like the
    /// mock's desktop cards: side by side when there's room, stacked when
    /// the window is narrow.
    fn preview_page_row(&mut self, ui: &mut Ui) {
        let gap = 18.0;
        let stats_w = 250.0;
        let panel_h = 220.0;
        // Room for the 9px offset shadows the panels paint past their rect.
        let usable_w = ui.available_width() - 10.0;

        if usable_w < stats_w + gap + 430.0 {
            let (preview_rect, _) =
                ui.allocate_exact_size(vec2(usable_w, panel_h), egui::Sense::hover());
            self.card_preview_panel(ui, preview_rect);
            ui.add_space(14.0);
            let (stats_rect, _) =
                ui.allocate_exact_size(vec2(usable_w, 200.0), egui::Sense::hover());
            self.session_stats_panel(ui, stats_rect);
            return;
        }

        let (row_rect, _) = ui.allocate_exact_size(vec2(usable_w, panel_h), egui::Sense::hover());
        let preview_rect =
            Rect::from_min_size(row_rect.min, vec2(row_rect.width() - stats_w - gap, panel_h));
        let stats_rect = Rect::from_min_size(
            pos2(preview_rect.right() + gap, row_rect.top()),
            vec2(stats_w, panel_h),
        );
        self.card_preview_panel(ui, preview_rect);
        self.session_stats_panel(ui, stats_rect);
    }

    fn card_preview_panel(&mut self, ui: &mut Ui, rect: Rect) {
        theme::paint_shadow(ui, rect, vec2(9.0, 9.0), palette::shadow(140));
        theme::paint_panel(ui, rect, palette::CREAM, 3.0);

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
            "\u{2606} card preview \u{2500}\u{2500} front / back",
            theme::pixel(15.0),
            palette::INK,
        );
        let flip_rect = Rect::from_min_size(
            pos2(header_rect.right() - 9.0 - 64.0, header_rect.center().y - 10.0),
            vec2(64.0, 20.0),
        );
        let flip_id = ui.id().with("flip-card");
        let flip_resp = ui.interact(flip_rect, flip_id, egui::Sense::click());
        ui.painter().rect(
            flip_rect,
            0,
            if flip_resp.hovered() { palette::YELLOW } else { palette::CREAM },
            Stroke::new(2.0, palette::INK),
            StrokeKind::Inside,
        );
        ui.painter().text(
            flip_rect.center(),
            egui::Align2::CENTER_CENTER,
            "flip",
            theme::pixel(12.0),
            palette::INK,
        );
        if flip_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if flip_resp.clicked() {
            self.preview_front = !self.preview_front;
        }

        let body_rect = Rect::from_min_max(pos2(rect.left(), header_rect.bottom()), rect.max);
        // The 106px "tap flip" hint card only fits when the panel is wide.
        let show_hint = rect.width() >= 460.0;
        ui.scope_builder(egui::UiBuilder::new().max_rect(body_rect.shrink(16.0)), |ui| {
            ui.horizontal(|ui| {
                let cards = self.cards_to_export();
                let card_w = if show_hint {
                    ui.available_width() - 14.0 - 106.0
                } else {
                    ui.available_width()
                };
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(Rect::from_min_size(ui.cursor().min, vec2(card_w, body_rect.height() - 32.0))),
                    |ui| {
                        theme::card(
                            ui,
                            palette::WHITE,
                            3.0,
                            vec2(5.0, 5.0),
                            palette::shadow(128),
                            egui::Margin::same(15),
                            |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.set_min_height(150.0);
                                ui.vertical(|ui| {
                                    match cards.first() {
                                        None => {
                                            ui.label(
                                                egui::RichText::new(
                                                    "no cards yet \u{2014} tick a line and a direction",
                                                )
                                                .font(theme::rounded(15.0))
                                                .color(palette::TEXT_MUTED),
                                            );
                                        }
                                        Some(card) => {
                                            let side = if self.preview_front { "FRONT" } else { "BACK" };
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{side} \u{2500}\u{2500} {} \u{27a1} {}",
                                                    card.direction().front().as_str(),
                                                    card.direction().back().as_str()
                                                ))
                                                .font(theme::pixel(12.0))
                                                .color(Color32::from_rgb(0x9C, 0x82, 0xAE)),
                                            );
                                            let text = if self.preview_front {
                                                card.front().as_str()
                                            } else {
                                                card.back().as_str()
                                            };
                                            ui.add_space(4.0);
                                            ui.label(
                                                egui::RichText::new(text)
                                                    .font(theme::rounded_bold(21.0))
                                                    .color(palette::INK),
                                            );
                                            ui.add_space(8.0);
                                            ui.horizontal(|ui| {
                                                if self.with_audio {
                                                    chip(ui, "\u{266a} audio attached", palette::TEAL_LIGHT, palette::INK, 11.0);
                                                }
                                                chip(
                                                    ui,
                                                    &format!("deck: {}", self.deck.trim()),
                                                    palette::PINK_PALE,
                                                    palette::INK,
                                                    11.0,
                                                );
                                            });
                                        }
                                    }
                                });
                            },
                        );
                    },
                );
                if show_hint {
                    ui.add_space(14.0);
                    theme::card(
                        ui,
                        palette::TEAL_PALE,
                        2.0,
                        Vec2::ZERO,
                        palette::shadow(0),
                        egui::Margin::same(9),
                        |ui| {
                            ui.set_min_width(106.0);
                            ui.set_min_height(body_rect.height() - 32.0);
                            ui.vertical_centered(|ui| {
                                ui.add_space(6.0);
                                ui.label(egui::RichText::new("\u{2605}").size(22.0));
                                ui.add_space(6.0);
                                ui.label(
                                    egui::RichText::new("tap flip to check the reverse")
                                        .font(theme::pixel(11.0))
                                        .color(palette::TEXT_BODY),
                                );
                            });
                        },
                    );
                }
            });
        });
    }

    fn session_stats_panel(&mut self, ui: &mut Ui, rect: Rect) {
        theme::paint_shadow(ui, rect, vec2(9.0, 9.0), palette::shadow(140));
        theme::paint_panel(ui, rect, palette::CREAM, 3.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink(13.0)), |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 7.0;
                ui.label(
                    egui::RichText::new("\u{2606} this session \u{2606}")
                        .font(theme::pixel(15.0))
                        .color(palette::INK),
                );
                ui.separator();
                ui.label(
                    egui::RichText::new(format!("captured \u{2500}\u{2500} {} lines", self.entries.len()))
                        .font(theme::rounded(13.0))
                        .color(palette::TEXT_LABEL),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "flagged as chrome \u{2500}\u{2500} {}",
                        self.chrome_flags.iter().filter(|f| **f).count()
                    ))
                    .font(theme::rounded(13.0))
                    .color(palette::TEXT_LABEL),
                );
                match (self.destination, self.duplicate_count) {
                    (Destination::AnkiConnect, Some(n)) => {
                        ui.label(
                            egui::RichText::new(format!("duplicates in deck \u{2500}\u{2500} {n}"))
                                .font(theme::rounded(13.0))
                                .color(palette::TEXT_LABEL),
                        );
                        if n > 0 {
                            ui.add_space(2.0);
                            egui::Frame::new()
                                .fill(palette::YELLOW)
                                .stroke(Stroke::new(2.0, palette::INK))
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "! {n} line(s) already exist in {} \u{2014} they'll be skipped, not duplicated.",
                                            self.deck.trim()
                                        ))
                                        .font(theme::pixel(11.5))
                                        .color(palette::INK),
                                    );
                                });
                        }
                    }
                    (Destination::AnkiConnect, None) => {
                        let text = match &self.duplicate_status {
                            DuplicateStatus::Running(_) => "duplicates in deck \u{2500}\u{2500} checking\u{2026}".to_owned(),
                            DuplicateStatus::Failed(e) => format!("duplicate check failed: {e}"),
                            DuplicateStatus::Idle => "duplicates in deck \u{2500}\u{2500} \u{2014}".to_owned(),
                        };
                        ui.label(egui::RichText::new(text).font(theme::rounded(12.0)).color(palette::TEXT_MUTED));
                    }
                    (Destination::ApkgFile, _) => {
                        ui.label(
                            egui::RichText::new("duplicates \u{2500}\u{2500} n/a for file export")
                                .font(theme::rounded(12.0))
                                .color(palette::TEXT_MUTED),
                        );
                    }
                }

                if !self.revise_note.is_empty() {
                    ui.add_space(2.0);
                    ui.label(egui::RichText::new(&self.revise_note).font(theme::pixel(11.5)).color(palette::TEXT_SOFT));
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(format!("kotoba \u{00a9} v{}", env!("CARGO_PKG_VERSION")))
                            .font(theme::pixel(11.0))
                            .color(palette::TEXT_MUTED),
                    );
                });
            });
        });
    }
}

fn directions_section(ui: &mut Ui, directions: &mut [(CardDirection, bool)]) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("\u{2606}").color(palette::PINK_HOT).font(theme::pixel(16.0)));
        ui.label(egui::RichText::new("Directions").font(theme::pixel(16.0)).color(palette::INK));
        ui.label(
            egui::RichText::new("\u{3069}\u{3063}\u{3061} \u{3080}\u{304d} \u{306e} \u{30ab}\u{30fc}\u{30c9}\u{ff1f}")
                .font(theme::rounded(12.0))
                .color(palette::TEXT_MUTED),
        );
    });
    ui.add_space(6.0);

    // `horizontal_wrapped` can't wrap these: a Frame-closure chip has no
    // intrinsic size until it has already been laid out, so the row just
    // overflows the window. Pack rows by measured label width instead.
    let avail = ui.available_width();
    let labels: Vec<String> = directions
        .iter()
        .map(|(direction, _)| {
            format!("{} \u{279c} {}", direction.front().as_str(), direction.back().as_str())
        })
        .collect();
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut row: Vec<usize> = Vec::new();
    let mut used = 0.0;
    for (i, label) in labels.iter().enumerate() {
        let text_w = ui
            .painter()
            .layout_no_wrap(label.clone(), theme::pixel(15.0), palette::INK)
            .size()
            .x;
        // mark box + margins + border + shadow + item gap
        let chip_w = text_w + 64.0;
        if !row.is_empty() && used + chip_w > avail {
            rows.push(std::mem::take(&mut row));
            used = 0.0;
        }
        used += chip_w;
        row.push(i);
    }
    if !row.is_empty() {
        rows.push(row);
    }
    for row in rows {
        ui.horizontal(|ui| {
            for i in row {
                if let (Some((_, on)), Some(label)) = (directions.get_mut(i), labels.get(i))
                    && toggle_chip(ui, *on, label).clicked()
                {
                    *on = !*on;
                }
            }
        });
        ui.add_space(6.0);
    }
}

fn lines_controls(ui: &mut Ui, app: &mut ExportApp) {
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new("\u{2606}").color(palette::PINK_HOT).font(theme::pixel(16.0)));
        ui.label(egui::RichText::new("Lines").font(theme::pixel(16.0)).color(palette::INK));
        if theme::button_sized(ui, "All", 13.0, palette::LAVENDER, palette::LAVENDER_HOVER, palette::INK, vec2(2.0, 2.0))
            .clicked()
        {
            app.selected.iter_mut().for_each(|s| *s = true);
        }
        if theme::button_sized(ui, "None", 13.0, palette::LAVENDER, palette::LAVENDER_HOVER, palette::INK, vec2(2.0, 2.0))
            .clicked()
        {
            app.selected.iter_mut().for_each(|s| *s = false);
        }
        let revising = matches!(app.revise_status, ReviseStatus::Running(_));
        let revision_ready = app.judge.is_some() && !revising;
        let (fill, hover) = if revision_ready {
            (palette::PINK, palette::PINK_HOT)
        } else {
            (Color32::from_rgb(0xE4, 0xDA, 0xEC), Color32::from_rgb(0xE4, 0xDA, 0xEC))
        };
        let resp = theme::button_sized(
            ui,
            "\u{2605} AI revision \u{2500}\u{2500} untick game chrome",
            13.0,
            fill,
            hover,
            if revision_ready { palette::CREAM } else { palette::TEXT_MUTED },
            vec2(2.0, 2.0),
        );
        if revising {
            ui.spinner();
        }
        if resp.clicked() && revision_ready {
            let ctx = ui.ctx().clone();
            app.start_revision(ctx);
        }
        let note = match &app.revise_status {
            ReviseStatus::Idle | ReviseStatus::Running(_) => String::new(),
            ReviseStatus::Done => app.revise_note.clone(),
            ReviseStatus::Failed(e) => format!("! {e}"),
        };
        if !note.is_empty() {
            ui.label(egui::RichText::new(note).font(theme::pixel(12.0)).color(palette::TEXT_SOFT));
        }
    });
}

fn language_line(ui: &mut Ui, code: &str, text: &str, is_original: bool, chip_bg: Color32) {
    ui.horizontal(|ui| {
        egui::Frame::new()
            .fill(chip_bg)
            .stroke(Stroke::new(2.0, palette::INK))
            .inner_margin(egui::Margin::symmetric(2, 2))
            .show(ui, |ui| {
                ui.add_sized(
                    [30.0, 0.0],
                    egui::Label::new(
                        egui::RichText::new(code).font(theme::pixel(12.0)).color(palette::INK),
                    ),
                );
            });
        if is_original {
            ui.label(egui::RichText::new(text).font(theme::rounded_bold(16.5)).color(palette::INK));
        } else {
            ui.label(egui::RichText::new(text).font(theme::rounded(15.5)).color(Color32::from_rgb(0x4A, 0x35, 0x60)));
        }
    });
}

fn pill(ui: &mut Ui, text: &str, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(2.0, palette::INK))
        .inner_margin(egui::Margin::symmetric(9, 4))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).font(theme::pixel(13.0)).color(palette::INK));
        });
}

fn chip(ui: &mut Ui, text: &str, bg: Color32, fg: Color32, size: f32) {
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(2.0, palette::INK))
        .inner_margin(egui::Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).font(theme::pixel(size)).color(fg));
        });
}

/// A compact toggle pill with a small check mark box, e.g. a direction like
/// "ja ➜ en". Sized to content, not full width.
fn toggle_chip(ui: &mut Ui, checked: bool, label: &str) -> egui::Response {
    let (bg, fg) = if checked {
        (palette::PINK, palette::CREAM)
    } else {
        (palette::CREAM, palette::INK)
    };
    let id = ui.id().with(("dir-chip", label));
    let (response, ()) = theme::card(ui, bg, 2.0, vec2(3.0, 3.0), palette::shadow(255), egui::Margin::symmetric(10, 5), |ui| {
        ui.horizontal(|ui| {
            let mark_size = vec2(18.0, 18.0);
            let (mark_rect, _) = ui.allocate_exact_size(mark_size, egui::Sense::hover());
            ui.painter().rect(mark_rect, 0, palette::WHITE, Stroke::new(2.0, palette::INK), StrokeKind::Inside);
            if checked {
                ui.painter().text(
                    mark_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "\u{2714}",
                    theme::pixel(13.0),
                    palette::PINK_HOT,
                );
            }
            ui.label(egui::RichText::new(label).font(theme::pixel(15.0)).color(fg));
        });
    });
    let interact = ui.interact(response.rect, id, egui::Sense::click());
    if interact.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    interact
}

/// A radio-style pill: circular dot + label, for the destination picker.
fn radio_pill(ui: &mut Ui, selected: bool, label: &str) -> egui::Response {
    let id = ui.id().with(("radio-pill", label));
    let bg = if selected { palette::TEAL_LIGHT } else { palette::CREAM };
    let (response, ()) = theme::card(ui, bg, 2.0, vec2(3.0, 3.0), palette::shadow(255), egui::Margin::symmetric(11, 5), |ui| {
        ui.horizontal(|ui| {
            let dot_size = vec2(16.0, 16.0);
            let (dot_rect, _) = ui.allocate_exact_size(dot_size, egui::Sense::hover());
            ui.painter()
                .circle_stroke(dot_rect.center(), 8.0, Stroke::new(2.0, palette::INK));
            ui.painter().circle_filled(dot_rect.center(), 8.0, palette::WHITE);
            if selected {
                ui.painter().circle_filled(dot_rect.center(), 3.5, palette::PINK_HOT);
            }
            ui.label(egui::RichText::new(label).font(theme::pixel(15.0)).color(palette::INK));
        });
    });
    let interact = ui.interact(response.rect, id, egui::Sense::click());
    if interact.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    interact
}
