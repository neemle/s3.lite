//! PORT OF go-src/internal/config/identity/openid/provider/provider.go (62 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

/// DiscoveryDoc - parses the output from openid-configuration
/// for example https://accounts.google.com/.well-known/openid-configuration
//
//nolint:unused
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct DiscoveryDoc {
    #[serde(rename = "issuer", default, skip_serializing_if = "String::is_empty")]
    pub issuer: String,
    #[serde(rename = "authorization_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub auth_endpoint: String,
    #[serde(rename = "token_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub token_endpoint: String,
    #[serde(rename = "end_session_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub end_session_endpoint: String,
    #[serde(rename = "userinfo_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub user_info_endpoint: String,
    #[serde(rename = "revocation_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub revocation_endpoint: String,
    #[serde(rename = "jwks_uri", default, skip_serializing_if = "String::is_empty")]
    pub jwks_uri: String,
    #[serde(rename = "response_types_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub response_types_supported: Vec<String>,
    #[serde(rename = "subject_types_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub subject_types_supported: Vec<String>,
    #[serde(rename = "id_token_signing_alg_values_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub id_token_signing_alg_values_supported: Vec<String>,
    #[serde(rename = "scopes_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub scopes_supported: Vec<String>,
    #[serde(rename = "token_endpoint_auth_methods_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub token_endpoint_auth_methods: Vec<String>,
    #[serde(rename = "claims_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub claims_supported: Vec<String>,
    #[serde(rename = "code_challenge_methods_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub code_challenge_methods_supported: Vec<String>,
}

/// User represents information about user.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct User {
    #[serde(rename = "username", default)]
    pub name: String,
    #[serde(rename = "id", default)]
    pub id: String,
    #[serde(rename = "enabled", default)]
    pub enabled: bool,
}

/// Standard errors.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ProviderError {
    #[error("function not implemented")]
    ErrNotImplemented,
    #[error("access_token expired or unauthorized")]
    ErrAccessTokenExpired,
}

pub fn err_not_implemented() -> Error {
    anyhow::Error::new(ProviderError::ErrNotImplemented)
}

pub(crate) fn err_access_token_expired() -> Error {
    anyhow::Error::new(ProviderError::ErrAccessTokenExpired)
}

/// err == ErrAccessTokenExpired
pub fn is_err_access_token_expired(err: &Error) -> bool {
    matches!(err.downcast_ref::<ProviderError>(), Some(ProviderError::ErrAccessTokenExpired))
}

/// Provider implements identity provider specific admin operations, such as
/// looking up users, fetching additional attributes etc.
#[async_trait::async_trait]
pub trait Provider: Send + Sync {
    async fn login_with_user(&self, username: &str, password: &str) -> Result<()>;
    async fn login_with_client_id(&self, client_id: &str, client_secret: &str) -> Result<()>;
    async fn lookup_user(&self, userid: &str) -> Result<User>;
}
