use crate::domain::provider::{ApiKey, ProviderKind, SecretRef};
use crate::ports::secret_store::{SecretError, SecretStore};

/// Where a resolved API key came from — surfaced in the settings UI and
/// startup logs so the user knows which credential is in effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    Env,
    Keyring,
}

impl KeySource {
    pub fn describe(self, kind: ProviderKind) -> String {
        match self {
            Self::Env => format!("environment variable {}", kind.env_var()),
            Self::Keyring => "OS keychain".to_owned(),
        }
    }
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum ResolveKeyError {
    #[error(
        "no {label} API key found: set {env_var} in the environment, or store one \
with `kotoba --set-api-key` or in the settings window"
    )]
    NotFound { label: &'static str, env_var: &'static str },
    #[error("environment variable {env_var} holds an invalid key: {reason}")]
    InvalidEnvKey { env_var: &'static str, reason: String },
    #[error("secret store: {0}")]
    Secret(#[from] SecretError),
}

/// Precedence: environment variable (escape hatch) over OS keychain.
/// `env_value` is `std::env::var(kind.env_var()).ok()` in production; tests
/// pass it directly so scenarios stay deterministic under parallel runs.
pub fn resolve_api_key(
    kind: ProviderKind,
    env_value: Option<String>,
    store: &dyn SecretStore,
) -> Result<(ApiKey, KeySource), ResolveKeyError> {
    if let Some(raw) = env_value {
        let key = ApiKey::new(&raw).map_err(|e| ResolveKeyError::InvalidEnvKey {
            env_var: kind.env_var(),
            reason: e.to_string(),
        })?;
        return Ok((key, KeySource::Env));
    }
    let secret_ref = SecretRef::for_provider(kind);
    match store.get(&secret_ref)? {
        Some(key) => Ok((key, KeySource::Keyring)),
        None => Err(ResolveKeyError::NotFound {
            label: kind.label(),
            env_var: kind.env_var(),
        }),
    }
}
