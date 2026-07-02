use std::sync::Mutex;

use async_trait::async_trait;
use kotoba::domain::settings::Settings;
use kotoba::ports::settings_store::{SettingsError, SettingsStore};

#[derive(Debug, Default)]
pub struct InMemorySettingsStore {
    state: Mutex<Option<Settings>>,
}

impl InMemorySettingsStore {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn seed(&self, settings: Settings) {
        let mut s = self.state.lock().expect("fake settings mutex poisoned");
        *s = Some(settings);
    }

    pub fn snapshot(&self) -> Option<Settings> {
        self.state
            .lock()
            .expect("fake settings mutex poisoned")
            .clone()
    }
}

#[async_trait]
impl SettingsStore for InMemorySettingsStore {
    async fn load(&self) -> Result<Settings, SettingsError> {
        self.state
            .lock()
            .expect("fake settings mutex poisoned")
            .clone()
            .ok_or(SettingsError::NoConfigDir)
    }

    async fn save(&self, settings: &Settings) -> Result<(), SettingsError> {
        let mut s = self.state.lock().expect("fake settings mutex poisoned");
        *s = Some(settings.clone());
        Ok(())
    }
}
