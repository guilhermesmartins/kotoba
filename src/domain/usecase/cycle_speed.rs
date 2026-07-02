use std::sync::Arc;

use crate::domain::typewriter::TypewriterSpeed;
use crate::ports::settings_store::{SettingsError, SettingsStore};

#[derive(Debug, thiserror::Error)]
pub enum CycleSpeedError {
    #[error("settings store: {0}")]
    Settings(#[from] SettingsError),
}

pub struct CycleSpeed {
    store: Arc<dyn SettingsStore>,
}

impl CycleSpeed {
    pub fn new(store: Arc<dyn SettingsStore>) -> Self {
        Self { store }
    }

    pub async fn run(&self) -> Result<TypewriterSpeed, CycleSpeedError> {
        let settings = self.store.load().await?;
        let new_speed = settings.reveal_speed().cycled();
        let updated = settings.with_reveal_speed(new_speed);
        self.store.save(&updated).await?;
        Ok(new_speed)
    }
}
