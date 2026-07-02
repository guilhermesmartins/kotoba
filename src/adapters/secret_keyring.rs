use crate::domain::provider::{ApiKey, SecretRef};
use crate::ports::secret_store::{SecretError, SecretStore};

/// OS-native secret storage via the `keyring` crate: macOS Keychain,
/// Windows Credential Manager, Linux Secret Service (needs a running
/// keyring daemon such as gnome-keyring or KWallet).
#[derive(Debug, Default)]
pub struct KeyringSecretStore;

impl KeyringSecretStore {
    pub fn new() -> Self {
        Self
    }

    fn entry(key: &SecretRef) -> Result<keyring::Entry, SecretError> {
        keyring::Entry::new(key.service(), key.account())
            .map_err(|e| SecretError::Unavailable(format!("{e}")))
    }
}

impl SecretStore for KeyringSecretStore {
    fn get(&self, key: &SecretRef) -> Result<Option<ApiKey>, SecretError> {
        let entry = Self::entry(key)?;
        match entry.get_password() {
            Ok(raw) => ApiKey::new(&raw)
                .map(Some)
                .map_err(|e| SecretError::Backend(format!("stored key invalid: {e}"))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(SecretError::Backend(format!("{e}"))),
        }
    }

    fn set(&self, key: &SecretRef, value: &ApiKey) -> Result<(), SecretError> {
        let entry = Self::entry(key)?;
        entry
            .set_password(value.expose())
            .map_err(|e| SecretError::Backend(format!("{e}")))
    }

    fn delete(&self, key: &SecretRef) -> Result<(), SecretError> {
        let entry = Self::entry(key)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(SecretError::Backend(format!("{e}"))),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// Touches the real OS keychain — run manually with
    /// `cargo test -- --ignored keyring_round_trip`.
    #[test]
    #[ignore = "writes to the real OS keychain"]
    fn keyring_round_trip() {
        let store = KeyringSecretStore::new();
        let secret_ref = SecretRef::new("dev.user.kotoba.test", "round-trip").unwrap();
        let key = ApiKey::new("sk-test-round-trip").unwrap();

        store.set(&secret_ref, &key).unwrap();
        let loaded = store.get(&secret_ref).unwrap().expect("key stored");
        assert_eq!(loaded.expose(), "sk-test-round-trip");

        store.delete(&secret_ref).unwrap();
        assert!(store.get(&secret_ref).unwrap().is_none());
    }
}
