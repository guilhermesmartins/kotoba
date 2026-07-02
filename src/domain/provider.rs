use crate::domain::error::DomainError;
use crate::domain::settings::ModelName;

pub const SECRET_SERVICE: &str = "dev.user.kotoba";

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum ProviderKind {
    #[default]
    OpenAi,
    OpenRouter,
}

impl ProviderKind {
    pub fn default_base_url(self) -> BaseUrl {
        let raw = match self {
            Self::OpenAi => "https://api.openai.com/v1",
            Self::OpenRouter => "https://openrouter.ai/api/v1",
        };
        BaseUrl(raw.to_owned())
    }

    pub fn default_model(self) -> ModelName {
        let raw = match self {
            Self::OpenAi => "gpt-4.1-mini",
            Self::OpenRouter => "openai/gpt-4.1-mini",
        };
        ModelName::from_default(raw)
    }

    pub fn env_var(self) -> &'static str {
        match self {
            Self::OpenAi => "OPENAI_API_KEY",
            Self::OpenRouter => "OPENROUTER_API_KEY",
        }
    }

    pub fn secret_account(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::OpenRouter => "openrouter",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI",
            Self::OpenRouter => "OpenRouter",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BaseUrl(String);

impl BaseUrl {
    pub fn new(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            return Err(DomainError::EmptyBaseUrl);
        }
        if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
            return Err(DomainError::InvalidBaseUrl(trimmed.to_owned()));
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, bon::Builder)]
pub struct ProviderConfig {
    kind: ProviderKind,
    base_url: BaseUrl,
    model: ModelName,
}

impl ProviderConfig {
    pub fn default_for(kind: ProviderKind) -> Self {
        Self {
            kind,
            base_url: kind.default_base_url(),
            model: kind.default_model(),
        }
    }

    pub fn kind(&self) -> ProviderKind {
        self.kind
    }

    pub fn base_url(&self) -> &BaseUrl {
        &self.base_url
    }

    pub fn model(&self) -> &ModelName {
        &self.model
    }

    pub fn with_kind(self, kind: ProviderKind) -> Self {
        Self { kind, ..self }
    }

    pub fn with_base_url(self, base_url: BaseUrl) -> Self {
        Self { base_url, ..self }
    }

    pub fn with_model(self, model: ModelName) -> Self {
        Self { model, ..self }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn new(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DomainError::EmptyApiKey);
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApiKey(<redacted>)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretRef {
    service: String,
    account: String,
}

impl SecretRef {
    pub fn new(service: &str, account: &str) -> Result<Self, DomainError> {
        let service_trimmed = service.trim();
        if service_trimmed.is_empty() {
            return Err(DomainError::EmptySecretService);
        }
        let account_trimmed = account.trim();
        if account_trimmed.is_empty() {
            return Err(DomainError::EmptySecretAccount);
        }
        Ok(Self {
            service: service_trimmed.to_owned(),
            account: account_trimmed.to_owned(),
        })
    }

    pub fn for_provider(kind: ProviderKind) -> Self {
        Self {
            service: SECRET_SERVICE.to_owned(),
            account: kind.secret_account().to_owned(),
        }
    }

    pub fn service(&self) -> &str {
        &self.service
    }

    pub fn account(&self) -> &str {
        &self.account
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn openai_defaults() {
        let k = ProviderKind::OpenAi;
        assert_eq!(k.default_base_url().as_str(), "https://api.openai.com/v1");
        assert_eq!(k.default_model().as_str(), "gpt-4.1-mini");
        assert_eq!(k.env_var(), "OPENAI_API_KEY");
        assert_eq!(k.secret_account(), "openai");
    }

    #[test]
    fn openrouter_defaults() {
        let k = ProviderKind::OpenRouter;
        assert_eq!(k.default_base_url().as_str(), "https://openrouter.ai/api/v1");
        assert_eq!(k.default_model().as_str(), "openai/gpt-4.1-mini");
        assert_eq!(k.env_var(), "OPENROUTER_API_KEY");
        assert_eq!(k.secret_account(), "openrouter");
    }

    #[test]
    fn default_kind_is_openai() {
        assert_eq!(ProviderKind::default(), ProviderKind::OpenAi);
    }

    #[test]
    fn base_url_accepts_https_and_strips_trailing_slash() {
        let u = BaseUrl::new("https://example.com/v1/").unwrap();
        assert_eq!(u.as_str(), "https://example.com/v1");
    }

    #[test]
    fn base_url_accepts_http_for_local_proxies() {
        assert!(BaseUrl::new("http://localhost:8080/v1").is_ok());
    }

    #[test]
    fn base_url_rejects_empty() {
        assert_eq!(BaseUrl::new(""), Err(DomainError::EmptyBaseUrl));
        assert_eq!(BaseUrl::new("  /  "), Err(DomainError::EmptyBaseUrl));
    }

    #[test]
    fn base_url_rejects_non_http_scheme() {
        assert!(matches!(
            BaseUrl::new("ftp://example.com"),
            Err(DomainError::InvalidBaseUrl(_))
        ));
        assert!(matches!(
            BaseUrl::new("api.openai.com/v1"),
            Err(DomainError::InvalidBaseUrl(_))
        ));
    }

    #[test]
    fn provider_config_default_for_wires_kind_defaults() {
        let c = ProviderConfig::default_for(ProviderKind::OpenRouter);
        assert_eq!(c.kind(), ProviderKind::OpenRouter);
        assert_eq!(c.base_url().as_str(), "https://openrouter.ai/api/v1");
        assert_eq!(c.model().as_str(), "openai/gpt-4.1-mini");
    }

    #[test]
    fn provider_config_with_mutators_return_new_config() {
        let c = ProviderConfig::default_for(ProviderKind::OpenAi);
        let c2 = c
            .clone()
            .with_base_url(BaseUrl::new("https://proxy.local/v1").unwrap());
        assert_eq!(c.base_url().as_str(), "https://api.openai.com/v1");
        assert_eq!(c2.base_url().as_str(), "https://proxy.local/v1");
    }

    #[test]
    fn api_key_rejects_empty() {
        assert_eq!(ApiKey::new(""), Err(DomainError::EmptyApiKey));
        assert_eq!(ApiKey::new("   "), Err(DomainError::EmptyApiKey));
    }

    #[test]
    fn api_key_debug_is_redacted() {
        let k = ApiKey::new("sk-secret").unwrap();
        assert_eq!(format!("{k:?}"), "ApiKey(<redacted>)");
        assert_eq!(k.expose(), "sk-secret");
    }

    #[test]
    fn secret_ref_validates_fields() {
        assert_eq!(
            SecretRef::new("", "openai"),
            Err(DomainError::EmptySecretService)
        );
        assert_eq!(
            SecretRef::new("svc", "  "),
            Err(DomainError::EmptySecretAccount)
        );
    }

    #[test]
    fn secret_ref_for_provider() {
        let r = SecretRef::for_provider(ProviderKind::OpenAi);
        assert_eq!(r.service(), "dev.user.kotoba");
        assert_eq!(r.account(), "openai");
    }
}
