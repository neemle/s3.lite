//! KES client (`kms_go::kes`) against an in-process mock of the KES REST API, plus checks of the
//! API-key certificate generation.
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine as _;
use serde_json::{json, Value};
use s3lite_crypto::kms_go::kes;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

type Keys = Arc<Mutex<HashSet<String>>>;

fn b64(d: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(d)
}
fn unb64(text: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(text).unwrap()
}
fn err(status: StatusCode, message: &str) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "message": message })))
}

pub async fn start_mock() -> String {
    let keys: Keys = Arc::new(Mutex::new(HashSet::new()));
    let app = Router::new()
        .route("/version", get(|| async { Json(json!({ "version": "mock-1", "commit": "abc" })) }))
        .route("/v1/status", get(|| async { Json(json!({ "version": "mock-1", "os": "windows", "arch": "amd64", "uptime": 5_000_000_000u64, "num_cpu": 8, "num_cpu_used": 4 })) }))
        .route(
            "/v1/key/create/{name}",
            post(|State(k): State<Keys>, Path(name): Path<String>| async move {
                if !k.lock().unwrap().insert(name) {
                    return Err(err(StatusCode::BAD_REQUEST, "key already exists"));
                }
                Ok(StatusCode::OK)
            }),
        )
        .route(
            "/v1/key/list/{*pattern}",
            get(|State(k): State<Keys>, Path(pattern): Path<String>| async move {
                let prefix = pattern.trim_end_matches('*').to_string();
                let mut names: Vec<String> = k.lock().unwrap().iter().filter(|n| n.starts_with(&prefix)).cloned().collect();
                names.sort();
                names.iter().map(|n| format!("{}\n", json!({ "name": n }))).collect::<String>()
            }),
        )
        .route(
            "/v1/key/generate/{name}",
            post(|State(k): State<Keys>, Path(name): Path<String>, Json(body): Json<Value>| async move {
                if !k.lock().unwrap().contains(&name) {
                    return Err(err(StatusCode::NOT_FOUND, "key does not exist"));
                }
                let plain = vec![7u8; 32];
                let ctx = body["context"].as_str().unwrap_or("").to_string();
                Ok(Json(json!({ "plaintext": b64(&plain), "ciphertext": b64(format!("{}|{}|{}", name, b64(&plain), ctx).as_bytes()) })))
            }),
        )
        .route(
            "/v1/key/decrypt/{name}",
            post(|State(k): State<Keys>, Path(name): Path<String>, Json(body): Json<Value>| async move {
                if !k.lock().unwrap().contains(&name) {
                    return Err(err(StatusCode::NOT_FOUND, "key does not exist"));
                }
                let ct = String::from_utf8(unb64(body["ciphertext"].as_str().unwrap_or(""))).unwrap_or_default();
                let parts: Vec<&str> = ct.split('|').collect();
                if parts.len() != 3 || parts[0] != name || parts[2] != body["context"].as_str().unwrap_or("") {
                    return Err(err(StatusCode::BAD_REQUEST, "decryption failed: ciphertext is not authentic"));
                }
                Ok(Json(json!({ "plaintext": parts[1] })))
            }),
        )
        .with_state(keys);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{}", address)
}

pub fn api_key() -> String {
    use ed25519_dalek::SigningKey;
    let sk = SigningKey::from_bytes(&[42u8; 32]);
    let mut raw = vec![0u8];
    raw.extend_from_slice(&sk.to_bytes());
    raw.extend_from_slice(sk.verifying_key().as_bytes());
    format!("kes:v1:{}", b64(&raw))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kes_client_against_mock() {
    let endpoint = start_mock().await;
    let key = kes::parse_api_key(&api_key()).expect("parse api key");
    // identity = hex(sha256(PKIX public key))
    assert_eq!(key.identity().len(), 64);
    let c = kes::new_client(&endpoint, key).expect("client");

    assert_eq!(c.version().await.unwrap(), "mock-1");
    let state = c.status().await.unwrap();
    assert_eq!((state.version.as_str(), state.cp_us, state.usable_cp_us), ("mock-1", 8, 4));
    assert_eq!(state.up_time, std::time::Duration::from_secs(5));

    c.create_key("my-key").await.expect("create");
    c.create_key("my-key-2").await.expect("create 2");
    let dup = c.create_key("my-key").await.expect_err("duplicate");
    assert_eq!(s3lite_errkit::find::<_, kes::Error>(&dup).unwrap().message, kes::ERR_KEY_EXISTS.message);

    let (names, next) = c.list_keys("my-", 1).await.unwrap();
    assert_eq!(names, vec!["my-key".to_string()]);
    assert_eq!(next, "my-key-2");
    let (names, next) = c.list_keys("", 0).await.unwrap();
    assert_eq!((names.len(), next.as_str()), (2, ""));

    let dek = c.generate_key("my-key", b"ctx").await.unwrap();
    assert_eq!(dek.plaintext, vec![7u8; 32]);
    assert_eq!(c.decrypt("my-key", &dek.ciphertext, b"ctx").await.unwrap(), dek.plaintext);
    let bad = c.decrypt("my-key", &dek.ciphertext, b"other").await.expect_err("wrong context");
    assert_eq!(s3lite_errkit::find::<_, kes::Error>(&bad).unwrap().message, kes::ERR_DECRYPT.message);
    let missing = c.generate_key("nope", b"").await.expect_err("missing key");
    let e = s3lite_errkit::find::<_, kes::Error>(&missing).unwrap();
    assert_eq!((e.status, e.message.as_ref()), (404, kes::ERR_KEY_NOT_FOUND.message.as_ref()));

    // connection failure surfaces as ConnError
    let dead = kes::new_client("http://127.0.0.1:1", kes::parse_api_key(&api_key()).unwrap()).unwrap();
    let e = dead.version().await.expect_err("dead endpoint");
    assert!(kes::is_conn_error(&e).is_some(), "{:#}", e);
}

#[test]
pub fn api_key_certificate_is_a_valid_self_signed_ed25519_cert() {
    use x509_parser::prelude::*;
    let key = kes::parse_api_key(&api_key()).unwrap();
    let cert: s3lite_crypto::internal::kms::tls::Certificate = kes::generate_certificate(&key).unwrap();
    assert_eq!(cert.certificate.len(), 1);
    let (rest, x509) = parse_x509_certificate(&cert.certificate[0]).expect("parse generated certificate");
    assert!(rest.is_empty());
    x509.verify_signature(None).expect("self signature");
    assert_eq!(x509.version(), X509Version::V3);
    let eku = x509.extended_key_usage().unwrap().unwrap().value;
    assert!(eku.client_auth);
    assert!(kes::parse_api_key("not-a-key").is_err());
}
