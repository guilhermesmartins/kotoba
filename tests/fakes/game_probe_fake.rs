use std::sync::Mutex;

use kotoba::domain::game_context::GameContext;
use kotoba::ports::game_context_probe::{GameContextError, GameContextProbe};

#[derive(Debug, Default)]
pub struct FakeGameContextProbe {
    current: Mutex<Option<GameContext>>,
}

impl FakeGameContextProbe {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_focused(&self, context: GameContext) {
        let mut c = self.current.lock().expect("fake probe mutex poisoned");
        *c = Some(context);
    }

    pub fn set_unavailable(&self) {
        let mut c = self.current.lock().expect("fake probe mutex poisoned");
        *c = None;
    }
}

impl GameContextProbe for FakeGameContextProbe {
    fn current(&self) -> Result<Option<GameContext>, GameContextError> {
        Ok(self
            .current
            .lock()
            .expect("fake probe mutex poisoned")
            .clone())
    }
}
