use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use kotoba::domain::dialogue::DialogueTranslation;
use kotoba::domain::game_context::GameContext;
use kotoba::domain::language::LanguageCode;
use kotoba::domain::subtitle::Subtitle;
use kotoba::ports::dialogue_translator::{
    DialogueTranslator, PartialDialogue, PartialDialogueCallback, TranslateError,
};

#[derive(Debug, Default)]
pub struct FakeDialogueTranslator {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    partials: Vec<PartialDialogue>,
    final_delay_ms: u64,
    response: Option<Result<DialogueTranslation, TranslateError>>,
    call_count: usize,
    last_target: Option<String>,
    last_targets: Vec<String>,
    last_game_process: Option<String>,
    last_game_title: Option<String>,
    last_prior: Option<String>,
}

impl FakeDialogueTranslator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn returns(&self, translation: DialogueTranslation) {
        let mut s = self.state.lock().expect("fake translator mutex poisoned");
        s.response = Some(Ok(translation));
    }

    pub fn fails_with(&self, err: TranslateError) {
        let mut s = self.state.lock().expect("fake translator mutex poisoned");
        s.response = Some(Err(err));
    }

    pub fn streams_partial(&self, partial: PartialDialogue) {
        let mut s = self.state.lock().expect("fake translator mutex poisoned");
        s.partials.push(partial);
    }

    pub fn delays_final_by_ms(&self, ms: u64) {
        let mut s = self.state.lock().expect("fake translator mutex poisoned");
        s.final_delay_ms = ms;
    }

    pub fn call_count(&self) -> usize {
        self.state
            .lock()
            .expect("fake translator mutex poisoned")
            .call_count
    }

    /// Every language the use case asked for, in order.
    pub fn last_targets(&self) -> Vec<String> {
        self.state
            .lock()
            .expect("fake translator mutex poisoned")
            .last_targets
            .clone()
    }

    pub fn last_target(&self) -> Option<String> {
        self.state
            .lock()
            .expect("fake translator mutex poisoned")
            .last_target
            .clone()
    }

    pub fn last_game_process(&self) -> Option<String> {
        self.state
            .lock()
            .expect("fake translator mutex poisoned")
            .last_game_process
            .clone()
    }

    pub fn last_game_title(&self) -> Option<String> {
        self.state
            .lock()
            .expect("fake translator mutex poisoned")
            .last_game_title
            .clone()
    }

    /// The prior line's dialogue text the use case sent with the last call.
    pub fn last_prior(&self) -> Option<String> {
        self.state
            .lock()
            .expect("fake translator mutex poisoned")
            .last_prior
            .clone()
    }

    fn record_call(
        &self,
        targets: &[LanguageCode],
        game: Option<&GameContext>,
        prior: Option<&Subtitle>,
    ) {
        let mut s = self.state.lock().expect("fake translator mutex poisoned");
        s.call_count += 1;
        s.last_prior = prior.map(|p| p.dialogue().as_str().to_owned());
        s.last_target = targets.first().map(|t| t.as_str().to_owned());
        s.last_targets = targets.iter().map(|t| t.as_str().to_owned()).collect();
        s.last_game_process = game
            .and_then(|g| g.process())
            .map(|p| p.as_str().to_owned());
        s.last_game_title = game.and_then(|g| g.title()).map(|t| t.as_str().to_owned());
    }

    fn scripted(&self) -> (Vec<PartialDialogue>, u64, Result<DialogueTranslation, TranslateError>) {
        let s = self.state.lock().expect("fake translator mutex poisoned");
        let response = s
            .response
            .clone()
            .unwrap_or_else(|| Err(TranslateError::Http("no response configured".into())));
        (s.partials.clone(), s.final_delay_ms, response)
    }
}

#[async_trait]
impl DialogueTranslator for FakeDialogueTranslator {
    async fn translate(
        &self,
        _png_bytes: &[u8],
        targets: &[LanguageCode],
        game: Option<&GameContext>,
        prior: Option<&Subtitle>,
    ) -> Result<DialogueTranslation, TranslateError> {
        self.record_call(targets, game, prior);
        let (_, _, response) = self.scripted();
        response
    }

    async fn translate_streaming(
        &self,
        _png_bytes: &[u8],
        targets: &[LanguageCode],
        game: Option<&GameContext>,
        prior: Option<&Subtitle>,
        on_partial: PartialDialogueCallback,
    ) -> Result<DialogueTranslation, TranslateError> {
        self.record_call(targets, game, prior);
        let (partials, delay_ms, response) = self.scripted();
        for p in &partials {
            on_partial(p);
        }
        if delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        }
        response
    }
}
