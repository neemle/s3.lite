
use crate::kes_client::ApiError;
use crate::prelude::Result;
use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;

/// Error is the error type of the KES client (HTTP status + message). `downcast_ref::<kes::Error>()` works.
pub type Error = ApiError;

/// ErrKeyExists is returned by a KES server when a client tries to create a key that already exists.
pub static ERR_KEY_EXISTS: ApiError = ApiError { status: 400, message: Cow::Borrowed("key already exists") };
/// ErrKeyNotFound is returned by a KES server when a client tries to access a key that does not exist.
pub static ERR_KEY_NOT_FOUND: ApiError = ApiError { status: 404, message: Cow::Borrowed("key does not exist") };
/// ErrNotAllowed is returned by a KES server when a client has no permission to access the API.
pub static ERR_NOT_ALLOWED: ApiError = ApiError { status: 403, message: Cow::Borrowed("prohibited by policy") };
/// ErrDecrypt is returned by a KES server when it cannot decrypt a ciphertext.
pub static ERR_DECRYPT: ApiError = ApiError { status: 400, message: Cow::Borrowed("decryption failed: ciphertext is not authentic") };

/// API describes a KES server API endpoint.
#[derive(Debug, Clone, Default)]
pub struct API {
    pub method: String,
    pub path: String,
    pub max_body: i64,
    pub timeout: Duration,
}

/// DEK is a data encryption key: the plaintext and its ciphertext (sealed by the KES key).
#[derive(Debug, Clone, Default)]
pub struct DEK {
    pub plaintext: Vec<u8>,
    pub ciphertext: Vec<u8>,
}

/// ConnError is returned for failures to connect to a KES server.
#[derive(Debug, Clone)]
pub struct ConnError {
    pub host: String,
    pub err: String,
}

impl std::fmt::Display for ConnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "kes: failed to connect to '{}': {}", self.host, self.err)
    }
}
impl std::error::Error for ConnError {}

/// IsConnError reports whether err is (or wraps) a connection error and returns it.
pub fn is_conn_error(err: &anyhow::Error) -> Option<ConnError> {
    s3lite_errkit::find::<_, ConnError>(err).cloned()
}

/// APIKey is a KES API key: the Ed25519 seed of its private key.
pub struct APIKey {
    seed: [u8; 32],
}

/// ParseAPIKey parses a KES API key string ("kes:v1:...").
pub fn parse_api_key(text: &str) -> Result<APIKey> {
    Ok(APIKey { seed: super::kes_impl::api_key_seed(text)? })
}

/// GenerateCertificate generates a self-signed client certificate from an API key.
pub fn generate_certificate(key: &APIKey) -> crate::internal::kms::tls::Certificate {
    super::kes_impl::generate_certificate(&key.seed)
}

/// Client is a KES client (cheap to clone).
#[derive(Clone)]
pub struct Client {
    /// Endpoints are the KES server endpoints.
    pub(crate) endpoints: Vec<String>,
    /// The HTTP stack: root CAs and the client certificate.
    pub(crate) http: Arc<super::kes_impl::KesHttp>,
}

impl Client {
    /// A client of the KES servers at `endpoints`, talking through `http`.
    pub(crate) fn new(endpoints: Vec<String>, http: super::kes_impl::KesHttp) -> Client {
        Client { endpoints, http: Arc::new(http) }
    }
}

use super::kes_impl::{b64, esc, unb64};

/// The string member `name` of a JSON object, or "" when it is absent.
fn string_member<'a>(json: &'a serde_json::Value, name: &str) -> &'a str {
    json.get(name).and_then(|value| value.as_str()).unwrap_or("")
}

impl Client {
    /// Version tries to fetch the version information from the KES server.
    pub async fn version(&self) -> Result<String> {
        let body = self.perform_round_trip(reqwest::Method::GET, "/version", None).await?;
        let json: serde_json::Value = serde_json::from_slice(&body)?;
        Ok(string_member(&json, "version").to_string())
    }

    /// Status succeeds when the KES server answers its status request.
    pub async fn status(&self) -> Result<()> {
        self.perform_round_trip(reqwest::Method::GET, "/v1/status", None).await?;
        Ok(())
    }

    /// APIs returns a list of all API endpoints supported by the KES server.
    pub async fn ap_is(&self) -> Result<Vec<API>> {
        let body = self.perform_round_trip(reqwest::Method::GET, "/v1/api", None).await?;
        let json: serde_json::Value = serde_json::from_slice(&body)?;
        Ok(json.as_array().map(|items| items.iter().map(Self::parse_api).collect()).unwrap_or_default())
    }

    fn parse_api(entry: &serde_json::Value) -> API {
        API {
            method: string_member(entry, "method").to_string(),
            path: string_member(entry, "path").to_string(),
            max_body: entry.get("max_body").and_then(serde_json::Value::as_i64).unwrap_or(0),
            timeout: Duration::from_nanos(entry.get("timeout").and_then(serde_json::Value::as_u64).unwrap_or(0)),
        }
    }

    /// CreateKey creates a new cryptographic key.
    pub async fn create_key(&self, name: &str) -> Result<()> {
        self.perform_round_trip(reqwest::Method::POST, &format!("/v1/key/create/{}", esc(name)), None).await?;
        Ok(())
    }

    /// DescribeKey asks the server about the key (the key info itself is not modelled; the call
    /// succeeds if the key exists and the client may access it).
    pub(crate) async fn describe_key(&self, name: &str) -> Result<()> {
        self.perform_round_trip(reqwest::Method::GET, &format!("/v1/key/describe/{}", esc(name)), None).await?;
        Ok(())
    }

    /// ListKeys lists the names of keys matching the prefix. Returns (names, continueAt).
    pub async fn list_keys(&self, prefix: &str, limit: i64) -> Result<(Vec<String>, String)> {
        let body = self.perform_round_trip(reqwest::Method::GET, &format!("/v1/key/list/{}*", esc(prefix)), None).await?;
        let mut names = Self::parse_key_names(&String::from_utf8_lossy(&body))?;
        names.sort();
        let mut continue_at = String::new();
        if limit > 0 && (names.len() as i64) > limit {
            continue_at = names[limit as usize].clone();
            names.truncate(limit as usize);
        }
        Ok((names, continue_at))
    }

    /// parseKeyNames extracts the key names from a JSON array or from JSON lines.
    fn parse_key_names(text: &str) -> Result<Vec<String>> {
        let trimmed = text.trim();
        if !trimmed.starts_with('[') {
            return Self::parse_key_name_lines(trimmed);
        }
        let json: Vec<serde_json::Value> = serde_json::from_str(trimmed)?;
        Ok(json.iter().filter_map(|entry| entry.get("name").and_then(|value| value.as_str())).map(str::to_string).collect())
    }

    /// parseKeyNameLines extracts the key names from JSON lines: {"name":"...","error":"..."}
    fn parse_key_name_lines(trimmed: &str) -> Result<Vec<String>> {
        let mut names: Vec<String> = Vec::new();
        for line in trimmed.lines().map(str::trim).filter(|line| !line.is_empty()) {
            names.extend(Self::parse_key_name_line(line)?);
        }
        Ok(names)
    }

    /// parseKeyNameLine extracts the key name of one JSON line, or the server's error message.
    fn parse_key_name_line(line: &str) -> Result<Option<String>> {
        let entry: serde_json::Value = serde_json::from_str(line)?;
        let message = string_member(&entry, "error");
        if !message.is_empty() {
            return Err(anyhow::Error::new(ApiError { status: 500, message: Cow::Owned(message.to_string()) }));
        }
        Ok(entry.get("name").and_then(|value| value.as_str()).map(str::to_string))
    }

    /// GenerateKey returns a new generated data encryption key (DEK) bound to the context.
    pub async fn generate_key(&self, name: &str, context: &[u8]) -> Result<DEK> {
        let payload = serde_json::json!({ "context": b64(context) });
        let body = self.perform_round_trip(reqwest::Method::POST, &format!("/v1/key/generate/{}", esc(name)), Some(payload)).await?;
        let json: serde_json::Value = serde_json::from_slice(&body)?;
        Ok(DEK { plaintext: unb64(string_member(&json, "plaintext"))?, ciphertext: unb64(string_member(&json, "ciphertext"))? })
    }

    /// Decrypt decrypts the ciphertext with the named key.
    pub async fn decrypt(&self, name: &str, ciphertext: &[u8], context: &[u8]) -> Result<Vec<u8>> {
        let payload = serde_json::json!({ "ciphertext": b64(ciphertext), "context": b64(context) });
        let body = self.perform_round_trip(reqwest::Method::POST, &format!("/v1/key/decrypt/{}", esc(name)), Some(payload)).await?;
        let json: serde_json::Value = serde_json::from_slice(&body)?;
        unb64(string_member(&json, "plaintext"))
    }

    /// HMAC computes the HMAC of msg with the named key.
    pub(crate) async fn hmac(&self, name: &str, message: &[u8]) -> Result<Vec<u8>> {
        let payload = serde_json::json!({ "message": b64(message) });
        let body = self.perform_round_trip(reqwest::Method::POST, &format!("/v1/key/hmac/{}", esc(name)), Some(payload)).await?;
        let json: serde_json::Value = serde_json::from_slice(&body)?;
        unb64(string_member(&json, "hmac"))
    }
}

#[cfg(test)]
#[path = "kes_tests.rs"]
pub(crate) mod kes_tests;
