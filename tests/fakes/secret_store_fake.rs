use std::collections::HashMap;
use std::sync::Mutex;

use kotoba::domain::provider::{ApiKey, SecretRef};
use kotoba::ports::secret_store::{SecretError, SecretStore};

#[derive(Debug, Default)]
pub struct FakeSecretStore {
    entries: Mutex<HashMap<SecretRef, ApiKey>>,
}

impl FakeSecretStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for FakeSecretStore {
    fn get(&self, key: &SecretRef) -> Result<Option<ApiKey>, SecretError> {
        Ok(self
            .entries
            .lock()
            .expect("fake secret store mutex poisoned")
            .get(key)
            .cloned())
    }

    fn set(&self, key: &SecretRef, value: &ApiKey) -> Result<(), SecretError> {
        self.entries
            .lock()
            .expect("fake secret store mutex poisoned")
            .insert(key.clone(), value.clone());
        Ok(())
    }

    fn delete(&self, key: &SecretRef) -> Result<(), SecretError> {
        self.entries
            .lock()
            .expect("fake secret store mutex poisoned")
            .remove(key);
        Ok(())
    }
}
