use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use async_trait::async_trait;

use crate::adapters::apkg_file::ApkgFileExporter;
use crate::domain::anki::{AnkiCard, CardDirection, DeckName};
use crate::domain::language::LanguageCode;
use crate::domain::speech::AudioClip;
use crate::domain::subtitle::DialogueText;
use crate::domain::transcript::{LineVerdict, TranscriptEntry};
use crate::domain::usecase::build_anki_cards::build_anki_cards;
use crate::domain::usecase::export_anki::{CardAudio, ExportAnki, ExportAnkiError, ExportReport};
use crate::domain::usecase::revise_transcript::ReviseTranscript;
use crate::ports::card_exporter::CardExporter;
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
        .map(|decks| {
            decks
                .iter()
                .map(|d| d.as_str().to_owned())
                .collect()
        })
        .unwrap_or_default();

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([760.0, 820.0])
            .with_min_inner_size([560.0, 480.0])
            .with_title("kotoba - Anki export"),
        ..Default::default()
    };

    let app = ExportApp::new(
        entries,
        known_decks,
        transcript_store,
        synthesizer,
        judge,
        exporter,
        runtime,
    );
    eframe::run_native(
        "kotoba-anki-export",
        native_options,
        Box::new(|_cc| Ok(Box::new(app))),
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
    Done(String),
    Failed(String),
}

struct ExportApp {
    entries: Vec<TranscriptEntry>,
    selected: Vec<bool>,
    directions: Vec<(CardDirection, bool)>,
    deck: String,
    known_decks: Vec<String>,
    destination: Destination,
    file_path: String,
    with_audio: bool,
    audio_available: bool,
    transcript_store: Arc<dyn TranscriptStore>,
    synthesizer: Option<Arc<dyn SpeechSynthesizer>>,
    judge: Option<Arc<dyn DialogueJudge>>,
    exporter: Arc<dyn CardExporter>,
    runtime: tokio::runtime::Runtime,
    status: ExportStatus,
    revise_status: ReviseStatus,
}

fn default_apkg_path() -> String {
    directories::UserDirs::new()
        .and_then(|dirs| dirs.download_dir().map(|p| p.join("kotoba-deck.apkg")))
        .and_then(|p| p.to_str().map(str::to_owned))
        .unwrap_or_else(|| "kotoba-deck.apkg".to_owned())
}

impl ExportApp {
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
        let directions = direction_pairs(&entries);
        let audio_available = synthesizer.is_some();
        Self {
            entries,
            selected,
            directions,
            deck: "kotoba".to_owned(),
            known_decks,
            destination: Destination::AnkiConnect,
            file_path: default_apkg_path(),
            with_audio: audio_available,
            audio_available,
            transcript_store,
            synthesizer,
            judge,
            exporter,
            runtime,
            status: ExportStatus::Idle,
            revise_status: ReviseStatus::Idle,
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
                Ok(runtime) => runtime
                    .block_on(async { ReviseTranscript::new(judge).run(&entries).await }),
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
                        if *verdict == LineVerdict::Noise
                            && let Some(keep) = self.selected.get_mut(index)
                        {
                            if *keep {
                                unticked += 1;
                            }
                            *keep = false;
                        }
                    }
                    self.revise_status = ReviseStatus::Done(if unticked == 0 {
                        "every line reads as dialogue".to_owned()
                    } else {
                        format!("{unticked} line(s) look like game chrome — unticked")
                    });
                }
                Ok(Err(e)) => self.revise_status = ReviseStatus::Failed(format!("{e}")),
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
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
                Err(e) => Err(ExportAnkiError::Export(
                    crate::ports::card_exporter::ExportError::Unreachable(format!(
                        "tokio runtime: {e}"
                    )),
                )),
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
                        "{} added, {}{}",
                        report.added,
                        destination,
                        if report.failed > 0 {
                            format!(", {} refused", report.failed)
                        } else {
                            String::new()
                        }
                    ));
                }
                Ok(Err(e)) => self.status = ExportStatus::Failed(format!("{e}")),
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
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
                self.directions.clear();
                self.status = ExportStatus::Done("transcript cleared".to_owned());
            }
            Err(e) => self.status = ExportStatus::Failed(format!("clear failed: {e}")),
        }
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

impl eframe::App for ExportApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_export();
        self.poll_revision();
        if matches!(self.status, ExportStatus::Running(..))
            || matches!(self.revise_status, ReviseStatus::Running(_))
        {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }

        egui::Panel::bottom("export_bar").show_inside(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Destination:");
                ui.radio_value(
                    &mut self.destination,
                    Destination::AnkiConnect,
                    "Add to Anki",
                )
                .on_hover_text("Anki must be open with the AnkiConnect add-on");
                ui.radio_value(&mut self.destination, Destination::ApkgFile, "Save .apkg file")
                    .on_hover_text("A deck package to import into any Anki later");
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Deck:");
                ui.add(egui::TextEdit::singleline(&mut self.deck).desired_width(160.0));
                if self.destination == Destination::AnkiConnect && !self.known_decks.is_empty() {
                    let mut pick: Option<usize> = None;
                    egui::ComboBox::from_id_salt("known_decks")
                        .selected_text("Your decks…")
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
                    ui.label("File:");
                    ui.add(egui::TextEdit::singleline(&mut self.file_path).desired_width(300.0));
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(self.audio_available, |ui| {
                    ui.checkbox(&mut self.with_audio, "Voice the front of each card")
                        .on_disabled_hover_text(
                            "No OpenAI API key found — set OPENAI_API_KEY or store one \
                             with `kotoba --set-api-key`",
                        );
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let cards = self.cards_to_export();
                let deck = DeckName::new(&self.deck);
                let running = matches!(self.status, ExportStatus::Running(..));
                let destination_ok = match self.destination {
                    Destination::AnkiConnect => true,
                    Destination::ApkgFile => !self.file_path.trim().is_empty(),
                };
                let ready = !cards.is_empty() && deck.is_ok() && destination_ok && !running;
                let label = match self.destination {
                    Destination::AnkiConnect => format!("Export {} card(s) to Anki", cards.len()),
                    Destination::ApkgFile => format!("Write {} card(s) to file", cards.len()),
                };
                if ui.add_enabled(ready, egui::Button::new(label)).clicked()
                    && let Ok(deck) = deck
                {
                    let ctx = ui.ctx().clone();
                    self.start_export(ctx, cards, deck);
                }
                if running {
                    ui.spinner();
                }
                if ui
                    .add_enabled(!self.entries.is_empty() && !running, egui::Button::new("Clear transcript"))
                    .on_hover_text("Forget this session's lines (export first!)")
                    .clicked()
                {
                    self.clear_transcript();
                }
            });
            match &self.status {
                ExportStatus::Idle => {}
                ExportStatus::Running(_, where_note) => {
                    if where_note.is_empty() {
                        ui.label("Exporting — Anki must stay open…");
                    } else {
                        ui.label("Writing the deck package…");
                    }
                }
                ExportStatus::Done(message) => {
                    ui.colored_label(egui::Color32::from_rgb(70, 160, 70), message);
                }
                ExportStatus::Failed(message) => {
                    ui.colored_label(egui::Color32::from_rgb(200, 80, 80), message);
                }
            }
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show_inside(ui, |ui| {
            ui.heading("Session review");
            if self.entries.is_empty() {
                ui.label("No lines in the transcript yet — play with kotoba watching, then come back.");
                return;
            }
            ui.label(format!(
                "{} line(s) this session. Pick the lines and the card directions, then export.",
                self.entries.len()
            ));
            ui.add_space(8.0);

            ui.label(egui::RichText::new("Directions").strong());
            ui.horizontal_wrapped(|ui| {
                for (direction, on) in &mut self.directions {
                    ui.checkbox(
                        on,
                        format!("{} → {}", direction.front().as_str(), direction.back().as_str()),
                    );
                }
            });
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Lines").strong());
                if ui.small_button("All").clicked() {
                    self.selected.iter_mut().for_each(|s| *s = true);
                }
                if ui.small_button("None").clicked() {
                    self.selected.iter_mut().for_each(|s| *s = false);
                }
                ui.separator();
                let revising = matches!(self.revise_status, ReviseStatus::Running(_));
                let revision_ready = self.judge.is_some() && !revising;
                if ui
                    .add_enabled(
                        revision_ready,
                        egui::Button::new("AI revision: untick game chrome").small(),
                    )
                    .on_hover_text(
                        "Asks the translation model which lines are actual dialogue and \
                         unticks menus, control hints, and ability names. Nothing is \
                         deleted — re-tick anything it gets wrong.",
                    )
                    .on_disabled_hover_text(if revising {
                        "Revision is running…"
                    } else {
                        "No API key available for the translation provider"
                    })
                    .clicked()
                {
                    let ctx = ui.ctx().clone();
                    self.start_revision(ctx);
                }
                if revising {
                    ui.spinner();
                }
                match &self.revise_status {
                    ReviseStatus::Idle | ReviseStatus::Running(_) => {}
                    ReviseStatus::Done(message) => {
                        ui.weak(message);
                    }
                    ReviseStatus::Failed(message) => {
                        ui.colored_label(egui::Color32::from_rgb(200, 80, 80), message);
                    }
                }
            });
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (entry, keep) in self.entries.iter().zip(self.selected.iter_mut()) {
                        ui.horizontal_top(|ui| {
                            ui.checkbox(keep, "");
                            ui.vertical(|ui| {
                                if let Some(speaker) = entry.subtitle().speaker() {
                                    ui.label(
                                        egui::RichText::new(speaker.as_str()).weak().italics(),
                                    );
                                }
                                if let Some(original) = entry.subtitle().original() {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{}: {}",
                                            entry.source_language().as_str(),
                                            original.as_str()
                                        ))
                                        .strong(),
                                    );
                                }
                                for line in entry.subtitle().translations().iter() {
                                    ui.label(format!(
                                        "{}: {}",
                                        line.language().as_str(),
                                        line.text().as_str()
                                    ));
                                }
                            });
                        });
                        ui.separator();
                    }
                });
        });
    }
}
