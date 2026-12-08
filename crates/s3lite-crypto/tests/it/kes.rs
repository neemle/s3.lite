//! An in-process mock of the KES REST API, and checks of the API-key handling.
//!
//! The key routes answer by the key name: `forbidden`, `broken` and `unsupported` make every key route answer 403,
//! 500 and 501; any other name must have been created first (404 otherwise).
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine as _;
use s3lite_crypto::kes_client::kes;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct MockState {
    keys: Arc<Mutex<HashSet<String>>>,
    describes: Arc<AtomicUsize>,
}

/// A running mock: its endpoint and the number of `describe` requests it received.
pub struct Mock {
    pub endpoint: String,
    pub describes: Arc<AtomicUsize>,
}

fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

fn unb64(text: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(text).unwrap()
}

pub fn failure(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "message": message }))).into_response()
}

/// The answer a key name forces, if it is one of the special names.
fn forced(name: &str) -> Option<Response> {
    match name {
        "forbidden" => Some(failure(StatusCode::FORBIDDEN, "prohibited by policy")),
        "broken" => Some(failure(StatusCode::INTERNAL_SERVER_ERROR, "disk on fire")),
        "unsupported" => Some(failure(StatusCode::NOT_IMPLEMENTED, "not implemented")),
        _ => None,
    }
}

fn require_key(state: &MockState, name: &str) -> Option<Response> {
    forced(name).or_else(|| (!state.keys.lock().unwrap().contains(name)).then(|| failure(StatusCode::NOT_FOUND, "key does not exist")))
}

async fn create_key(State(state): State<MockState>, Path(name): Path<String>) -> Response {
    if let Some(answer) = forced(&name) {
        return answer;
    }
    if !state.keys.lock().unwrap().insert(name) {
        return failure(StatusCode::BAD_REQUEST, "key already exists");
    }
    StatusCode::OK.into_response()
}

async fn describe_key(State(state): State<MockState>, Path(_name): Path<String>) -> StatusCode {
    state.describes.fetch_add(1, Ordering::SeqCst);
    StatusCode::OK
}

async fn list_keys(State(state): State<MockState>, Path(pattern): Path<String>) -> String {
    let prefix = pattern.trim_end_matches('*').to_string();
    let mut names: Vec<String> = state.keys.lock().unwrap().iter().filter(|name| name.starts_with(&prefix)).cloned().collect();
    names.sort();
    names.iter().map(|name| format!("{}\n", json!({ "name": name }))).collect()
}

async fn generate_key(State(state): State<MockState>, Path(name): Path<String>, Json(body): Json<Value>) -> Response {
    if let Some(answer) = require_key(&state, &name) {
        return answer;
    }
    let plain = vec![7u8; 32];
    let context = body["context"].as_str().unwrap_or("").to_string();
    Json(json!({ "plaintext": b64(&plain), "ciphertext": b64(format!("{}|{}|{}", name, b64(&plain), context).as_bytes()) })).into_response()
}

async fn decrypt(State(state): State<MockState>, Path(name): Path<String>, Json(body): Json<Value>) -> Response {
    if let Some(answer) = require_key(&state, &name) {
        return answer;
    }
    let ciphertext = String::from_utf8(unb64(body["ciphertext"].as_str().unwrap_or(""))).unwrap_or_default();
    let parts: Vec<&str> = ciphertext.split('|').collect();
    if parts.len() != 3 || parts[0] != name || parts[2] != body["context"].as_str().unwrap_or("") {
        return failure(StatusCode::BAD_REQUEST, "decryption failed: ciphertext is not authentic");
    }
    Json(json!({ "plaintext": parts[1] })).into_response()
}

async fn hmac(State(state): State<MockState>, Path(name): Path<String>, Json(body): Json<Value>) -> Response {
    if let Some(answer) = require_key(&state, &name) {
        return answer;
    }
    let message = unb64(body["message"].as_str().unwrap_or(""));
    Json(json!({ "hmac": b64(&[message.as_slice(), b"|mac"].concat()) })).into_response()
}

fn mock_router(state: MockState) -> Router {
    Router::new()
        .route("/version", get(|| async { Json(json!({ "version": "mock-1", "commit": "abc" })) }))
        .route("/v1/status", get(|| async { Json(json!({ "version": "mock-1", "os": "linux", "arch": "amd64", "uptime": 5_000_000_000u64 })) }))
        .route(
            "/v1/api",
            get(|| async {
                Json(json!([
                    { "method": "GET", "path": "/version", "max_body": 0, "timeout": 15_000_000_000u64 },
                    { "method": "POST", "path": "/v1/key/create/{name}", "max_body": 1_000_000, "timeout": 15_000_000_000u64 },
                    {}
                ]))
            }),
        )
        .route("/v1/key/create/{name}", post(create_key))
        .route("/v1/key/describe/{name}", get(describe_key))
        .route("/v1/key/list/{*pattern}", get(list_keys))
        .route("/v1/key/generate/{name}", post(generate_key))
        .route("/v1/key/decrypt/{name}", post(decrypt))
        .route("/v1/key/hmac/{name}", post(hmac))
        .with_state(state)
}

/// Serves `router` on a free local port and returns its endpoint.
pub async fn serve(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{address}")
}

pub async fn start_mock_counting() -> Mock {
    let state = MockState::default();
    let describes = state.describes.clone();
    Mock { endpoint: serve(mock_router(state)).await, describes }
}

pub async fn start_mock() -> String {
    start_mock_counting().await.endpoint
}

/// A KMS connected to the KES servers at `endpoints` (comma separated) with an API key; its default key is `my-key`.
pub async fn connect(endpoints: &str) -> Box<s3lite_crypto::internal::kms::KMS> {
    use super::common::env_with;
    let _env = env_with(&[("S3LITE_KMS_KES_ENDPOINT", endpoints), ("S3LITE_KMS_KES_KEY_NAME", "my-key"), ("S3LITE_KMS_KES_API_KEY", &api_key())]);
    s3lite_crypto::internal::kms::open_connection(tokio_util::sync::CancellationToken::new(), None).await.unwrap()
}

/// A KES API key whose Ed25519 key derives from `seed_byte`.
pub fn api_key_from(seed_byte: u8) -> String {
    use ed25519_dalek::SigningKey;
    let signing_key = SigningKey::from_bytes(&[seed_byte; 32]);
    let mut raw = vec![0u8];
    raw.extend_from_slice(&signing_key.to_bytes());
    raw.extend_from_slice(signing_key.verifying_key().as_bytes());
    format!("kes:v1:{}", b64(&raw))
}

pub fn api_key() -> String {
    api_key_from(42)
}

#[test]
fn api_key_certificate_is_a_valid_self_signed_ed25519_cert() {
    use x509_parser::prelude::*;
    let key = kes::parse_api_key(&api_key()).unwrap();
    let cert = kes::generate_certificate(&key);
    assert_eq!(cert.certificate.len(), 1);
    let (rest, x509) = parse_x509_certificate(&cert.certificate[0]).expect("parse generated certificate");
    assert!(rest.is_empty());
    x509.verify_signature(None).expect("self signature");
    assert_eq!(x509.version(), X509Version::V3);
    let eku = x509.extended_key_usage().unwrap().unwrap().value;
    assert!(eku.client_auth);
    assert_eq!(cert.private_key.len(), 48, "a PKCS#8 Ed25519 private key");
}

#[test]
fn api_keys_are_accepted_with_or_without_the_algorithm_byte_and_nothing_else() {
    let seed = [42u8; 32];
    let key_pair = [seed.as_slice(), ed25519_dalek::SigningKey::from_bytes(&seed).verifying_key().as_bytes()].concat();
    let with_algorithm = [[0u8].as_slice(), key_pair.as_slice()].concat();
    let accepted = [format!("kes:v1:{}", b64(&key_pair)), format!("kes:v1:{}", b64(&with_algorithm)), format!("kes:v1: {} ", b64(&with_algorithm))];
    for text in accepted {
        assert!(kes::parse_api_key(&text).is_ok(), "{text}");
    }
    let refused = [
        ("no-prefix".to_string(), "not a kes:v1 string"),
        (format!("kes:v2:{}", b64(&key_pair)), "another version"),
        ("kes:v1:!!!not-base64".to_string(), "not base64"),
        (format!("kes:v1:{}", b64(&key_pair[..40])), "too short"),
        (format!("kes:v1:{}", b64(&[with_algorithm.as_slice(), &[0u8]].concat())), "too long"),
    ];
    for (text, why) in refused {
        let error = kes::parse_api_key(&text).err().unwrap_or_else(|| panic!("{why}: expected an error"));
        assert_eq!(error.to_string(), "kes: invalid API key", "{why}");
    }
}

#[test]
fn only_connection_failures_are_connection_errors() {
    assert!(kes::is_conn_error(&anyhow::anyhow!("something else")).is_none());
    assert!(kes::is_conn_error(&anyhow::Error::new(kes::ERR_NOT_ALLOWED.clone())).is_none());
    let wrapped = anyhow::Error::new(kes::ConnError { host: "h".into(), err: "refused".into() }).context("while listing keys");
    let found = kes::is_conn_error(&wrapped).expect("found through the context");
    assert_eq!(found.to_string(), "kes: failed to connect to 'h': refused");
}

#[test]
fn api_errors_are_the_same_error_when_their_messages_are_equal() {
    let other_status = kes::Error { status: 403, message: kes::ERR_KEY_EXISTS.message.clone() };
    assert_eq!(other_status, kes::ERR_KEY_EXISTS, "servers of other versions answer one condition with other statuses");
    assert_ne!(kes::ERR_KEY_EXISTS, kes::ERR_KEY_NOT_FOUND);
    assert_eq!(kes::ERR_DECRYPT.to_string(), "decryption failed: ciphertext is not authentic");
}
