//! vendor shim `option` (owner: G1) -- `google.golang.org/api/option` client options
//! (consumed by `vendor::storage::NewClient(Vec<ClientOption>)` for the GCS warm backend).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// option.ClientOption
#[derive(Debug, Clone)]
pub enum ClientOption {
    CredentialsJSON(Vec<u8>),
    CredentialsFile(String),
    Scopes(Vec<String>),
    UserAgent(String),
    Endpoint(String),
    APIKey(String),
    QuotaProject(String),
    WithoutAuthentication,
    WithTelemetryDisabled,
}

/// Anything `WithScopes` accepts (Go: `scope ...string`).
pub trait IntoScopes {
    fn into_scopes(self) -> Vec<String>;
}
impl IntoScopes for &str {
    fn into_scopes(self) -> Vec<String> {
        vec![self.to_string()]
    }
}
impl IntoScopes for String {
    fn into_scopes(self) -> Vec<String> {
        vec![self]
    }
}
impl IntoScopes for &String {
    fn into_scopes(self) -> Vec<String> {
        vec![self.clone()]
    }
}
impl IntoScopes for Vec<String> {
    fn into_scopes(self) -> Vec<String> {
        self
    }
}
impl IntoScopes for Vec<&str> {
    fn into_scopes(self) -> Vec<String> {
        self.into_iter().map(|s| s.to_string()).collect()
    }
}
impl IntoScopes for &[&str] {
    fn into_scopes(self) -> Vec<String> {
        self.iter().map(|s| s.to_string()).collect()
    }
}

/// option.WithCredentialsJSON
pub fn WithCredentialsJSON(p: impl Into<Vec<u8>>) -> ClientOption {
    ClientOption::CredentialsJSON(p.into())
}

/// option.WithCredentialsFile
pub fn WithCredentialsFile(filename: impl Into<String>) -> ClientOption {
    ClientOption::CredentialsFile(filename.into())
}

/// option.WithScopes
pub fn WithScopes<S: IntoScopes>(scope: S) -> ClientOption {
    ClientOption::Scopes(scope.into_scopes())
}

/// option.WithUserAgent
pub fn WithUserAgent(ua: impl Into<String>) -> ClientOption {
    ClientOption::UserAgent(ua.into())
}

/// option.WithEndpoint
pub fn WithEndpoint(url: impl Into<String>) -> ClientOption {
    ClientOption::Endpoint(url.into())
}

/// option.WithAPIKey
pub fn WithAPIKey(key: impl Into<String>) -> ClientOption {
    ClientOption::APIKey(key.into())
}

/// option.WithQuotaProject
pub fn WithQuotaProject(p: impl Into<String>) -> ClientOption {
    ClientOption::QuotaProject(p.into())
}

/// option.WithoutAuthentication
pub fn WithoutAuthentication() -> ClientOption {
    ClientOption::WithoutAuthentication
}

/// option.WithTelemetryDisabled
pub fn WithTelemetryDisabled() -> ClientOption {
    ClientOption::WithTelemetryDisabled
}
