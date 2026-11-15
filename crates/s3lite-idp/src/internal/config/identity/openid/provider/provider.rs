//! PORT OF go-src/internal/config/identity/openid/provider/provider.go (62 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

/// DiscoveryDoc - parses the output from openid-configuration
/// for example https://accounts.google.com/.well-known/openid-configuration
//
//nolint:unused
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct DiscoveryDoc {
    #[serde(rename = "issuer", default, skip_serializing_if = "String::is_empty")]
    pub Issuer: String,
    #[serde(rename = "authorization_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub AuthEndpoint: String,
    #[serde(rename = "token_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub TokenEndpoint: String,
    #[serde(rename = "end_session_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub EndSessionEndpoint: String,
    #[serde(rename = "userinfo_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub UserInfoEndpoint: String,
    #[serde(rename = "revocation_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub RevocationEndpoint: String,
    #[serde(rename = "jwks_uri", default, skip_serializing_if = "String::is_empty")]
    pub JwksURI: String,
    #[serde(rename = "response_types_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub ResponseTypesSupported: Vec<String>,
    #[serde(rename = "subject_types_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub SubjectTypesSupported: Vec<String>,
    #[serde(rename = "id_token_signing_alg_values_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub IDTokenSigningAlgValuesSupported: Vec<String>,
    #[serde(rename = "scopes_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub ScopesSupported: Vec<String>,
    #[serde(rename = "token_endpoint_auth_methods_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub TokenEndpointAuthMethods: Vec<String>,
    #[serde(rename = "claims_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub ClaimsSupported: Vec<String>,
    #[serde(rename = "code_challenge_methods_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub CodeChallengeMethodsSupported: Vec<String>,
}

/// User represents information about user.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct User {
    #[serde(rename = "username", default)]
    pub Name: String,
    #[serde(rename = "id", default)]
    pub ID: String,
    #[serde(rename = "enabled", default)]
    pub Enabled: bool,
}

/// Standard errors.
#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("function not implemented")]
    ErrNotImplemented,
    #[error("access_token expired or unauthorized")]
    ErrAccessTokenExpired,
}

pub fn ErrNotImplemented() -> Error {
    anyhow::Error::new(ProviderError::ErrNotImplemented)
}

pub fn ErrAccessTokenExpired() -> Error {
    anyhow::Error::new(ProviderError::ErrAccessTokenExpired)
}

/// err == ErrNotImplemented
pub fn IsErrNotImplemented(err: &Error) -> bool {
    matches!(err.downcast_ref::<ProviderError>(), Some(ProviderError::ErrNotImplemented))
}

/// err == ErrAccessTokenExpired
pub fn IsErrAccessTokenExpired(err: &Error) -> bool {
    matches!(err.downcast_ref::<ProviderError>(), Some(ProviderError::ErrAccessTokenExpired))
}

/// Provider implements identity provider specific admin operations, such as
/// looking up users, fetching additional attributes etc.
#[async_trait::async_trait]
pub trait Provider: Send + Sync {
    async fn LoginWithUser(&self, username: &str, password: &str) -> Result<()>;
    async fn LoginWithClientID(&self, clientID: &str, clientSecret: &str) -> Result<()>;
    async fn LookupUser(&self, userid: &str) -> Result<User>;
}
