//! The KMS connection over KES: what every `Conn` call asks of the server and how an answer of the protocol, a 403,
//! a 404, a 501 and an endpoint that is not there become a `kms::Error`.
use super::*;
use crate::internal::kms::context::Context;
use crate::kes_client::kes::kes_tests::{client_for, fake_kes, json_answer, text_answer};
use serde_json::json;

fn kms_error(error: &anyhow::Error) -> Error {
    s3lite_errkit::find::<_, Error>(error).unwrap_or_else(|| panic!("a kms::Error in `{error}`")).clone()
}

fn conn(endpoint: String) -> KesConn {
    KesConn { client: Arc::new(client_for(vec![endpoint])) }
}

fn generate(name: &str) -> GenerateKeyRequest {
    GenerateKeyRequest { name: name.to_string(), ..Default::default() }
}

fn decrypt(name: &str, ciphertext: &[u8]) -> DecryptRequest {
    DecryptRequest { name: name.to_string(), ciphertext: ciphertext.to_vec(), ..Default::default() }
}

fn dek_context() -> Context {
    Context(HashMap::from([("bucket".to_string(), "photos".to_string())]))
}

fn base64_of(text: Vec<u8>) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(text)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn version_and_the_api_list_come_from_the_server() {
    let server = fake_kes(vec![
        ("GET /version", json_answer(200, json!({ "version": "mock-1" }))),
        ("GET /v1/api", json_answer(200, json!([{ "method": "POST", "path": "/v1/key/create/{name}", "max_body": 1_000_000, "timeout": 15_000_000_000u64 }]))),
    ])
    .await;
    let connection = conn(server.endpoint.clone());
    assert_eq!(connection.version().await.expect("the version"), "mock-1");
    assert_eq!(
        connection.ap_is().await.expect("the API list"),
        vec![admin_types::KMSAPI { method: "POST".into(), path: "/v1/key/create/{name}".into(), max_body: 1_000_000, timeout: 15 }]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forbidden_api_list_is_a_permission_error_and_any_other_failure_an_internal_one() {
    let forbidden = fake_kes(vec![("GET /v1/api", json_answer(403, json!({ "message": "prohibited by policy" })))]).await;
    assert_eq!(kms_error(&conn(forbidden.endpoint.clone()).ap_is().await.expect_err("a forbidden API list")), ERR_PERMISSION);

    let broken = fake_kes(vec![("GET /v1/api", json_answer(500, json!({ "message": "disk on fire" })))]).await;
    let error = kms_error(&conn(broken.endpoint.clone()).ap_is().await.expect_err("a failed API list"));
    assert_eq!((error.code, error.api_code, error.err), (500, "kms:InternalError", "failed to list KMS APIs"));
    assert_eq!(error.cause.as_deref(), Some("disk on fire"), "the server message is kept as the cause");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_status_of_one_endpoint_is_online_offline_or_a_permission_error() {
    let online = fake_kes(vec![("GET /v1/status", json_answer(200, json!({ "version": "mock-1" })))]).await;
    let endpoint = online.endpoint.clone();
    assert_eq!(conn(endpoint.clone()).status().await.expect("the status"), HashMap::from([(endpoint, admin_types::ITEM_ONLINE)]));

    let offline = fake_kes(vec![("GET /v1/status", json_answer(500, json!({ "message": "disk on fire" })))]).await;
    let endpoint = offline.endpoint.clone();
    assert_eq!(conn(endpoint.clone()).status().await.expect("a failed status probe"), HashMap::from([(endpoint, admin_types::ITEM_OFFLINE)]));

    let forbidden = fake_kes(vec![("GET /v1/status", json_answer(403, json!({ "message": "prohibited by policy" })))]).await;
    assert_eq!(kms_error(&conn(forbidden.endpoint.clone()).status().await.expect_err("a forbidden status probe")), ERR_PERMISSION);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_several_endpoints_every_one_is_probed() {
    let live = fake_kes(vec![("GET /v1/status", json_answer(200, json!({ "version": "mock-1" })))]).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let dead = format!("http://{}", listener.local_addr().expect("the address of the closed port"));
    drop(listener);
    let connection = KesConn { client: Arc::new(client_for(vec![live.endpoint.clone(), dead.clone()])) };
    assert_eq!(
        connection.status().await.expect("both endpoints probed"),
        HashMap::from([(live.endpoint.clone(), admin_types::ITEM_ONLINE), (dead, admin_types::ITEM_OFFLINE)])
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn listed_keys_keep_their_name_and_the_continue_token() {
    let server = fake_kes(vec![("GET /v1/key/list/a*", text_answer(200, "{\"name\":\"ab\"}\n{\"name\":\"ac\"}\n"))]).await;
    let (keys, continue_at) = conn(server.endpoint.clone())
        .list_keys(&ListRequest { prefix: "a".into(), continue_at: String::new(), limit: 1 })
        .await
        .expect("the listed keys");
    assert_eq!(keys, vec![admin_types::KMSKeyInfo { name: "ab".into(), ..Default::default() }]);
    assert_eq!(continue_at, "ac");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn creating_a_key_maps_a_duplicate_a_refusal_and_a_failure() {
    let server = fake_kes(vec![("POST /v1/key/create/one", json_answer(200, json!({}))) ]).await;
    assert!(conn(server.endpoint.clone()).create_key(&CreateKeyRequest { name: "one".into() }).await.is_ok());

    let cases = [
        (400, json!({ "message": "key already exists" }), ERR_KEY_EXISTS),
        (403, json!({ "message": "prohibited by policy" }), ERR_PERMISSION),
    ];
    for (status, body, expected) in cases {
        let server = fake_kes(vec![("POST /v1/key/create/two", json_answer(status, body))]).await;
        let error = conn(server.endpoint.clone()).create_key(&CreateKeyRequest { name: "two".into() }).await.expect_err("a refused create");
        assert_eq!(kms_error(&error), expected, "status {status}");
    }

    let broken = fake_kes(vec![("POST /v1/key/create/three", json_answer(500, json!({ "message": "disk on fire" })))]).await;
    let error = kms_error(&conn(broken.endpoint.clone()).create_key(&CreateKeyRequest { name: "three".into() }).await.expect_err("a failed create"));
    assert_eq!((error.code, error.api_code), (500, "kms:KeyCreationFailed"));
    assert_eq!(error.cause.as_deref(), Some("disk on fire"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_generated_key_carries_the_requested_name_and_both_halves_of_the_dek() {
    let server = fake_kes(vec![("POST /v1/key/generate/mykey", json_answer(200, json!({ "plaintext": "cGxhaW4=", "ciphertext": "Y2lwaGVy" })))]).await;
    let dek = conn(server.endpoint.clone())
        .generate_key(&GenerateKeyRequest { name: "mykey".into(), associated_data: dek_context() })
        .await
        .expect("a generated DEK");
    assert_eq!((dek.key_id.as_str(), dek.plaintext.as_slice(), dek.ciphertext.as_slice()), ("mykey", b"plain".as_slice(), b"cipher".as_slice()));
    let payload: serde_json::Value = serde_json::from_str(&server.requests()[0].body).expect("the request body is JSON");
    assert_eq!(payload["context"], json!(base64_of(dek_context().marshal_text().expect("the associated data"))), "the associated data is what the server binds the key to");

    let cases = [
        (404, json!({ "message": "key does not exist" }), ERR_KEY_NOT_FOUND),
        (403, json!({ "message": "prohibited by policy" }), ERR_PERMISSION),
    ];
    for (status, body, expected) in cases {
        let server = fake_kes(vec![("POST /v1/key/generate/gone", json_answer(status, body))]).await;
        let error = conn(server.endpoint.clone()).generate_key(&generate("gone")).await.expect_err("a refused generate");
        assert_eq!(kms_error(&error), expected, "status {status}");
    }

    let broken = fake_kes(vec![("POST /v1/key/generate/broken", json_answer(500, json!({ "message": "disk on fire" })))]).await;
    let error = kms_error(&conn(broken.endpoint.clone()).generate_key(&generate("broken")).await.expect_err("a failed generate"));
    assert_eq!((error.code, error.api_code), (500, "kms:KeyGenerationFailed"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decrypting_binds_the_context_and_maps_every_refusal() {
    let server = fake_kes(vec![("POST /v1/key/decrypt/mykey", json_answer(200, json!({ "plaintext": "c2VjcmV0" })))]).await;
    let request = DecryptRequest { name: "mykey".into(), ciphertext: b"sealed".to_vec(), associated_data: dek_context(), ..Default::default() };
    assert_eq!(conn(server.endpoint.clone()).decrypt(&request).await.expect("the plaintext"), b"secret");
    let payload: serde_json::Value = serde_json::from_str(&server.requests()[0].body).expect("the request body is JSON");
    assert_eq!(payload["ciphertext"], json!("c2VhbGVk"));
    assert_eq!(payload["context"], json!(base64_of(dek_context().marshal_text().expect("the associated data"))));

    let cases = [
        (404, json!({ "message": "key does not exist" }), ERR_KEY_NOT_FOUND),
        (400, json!({ "message": "decryption failed: ciphertext is not authentic" }), ERR_DECRYPT),
        (403, json!({ "message": "prohibited by policy" }), ERR_PERMISSION),
    ];
    for (status, body, expected) in cases {
        let server = fake_kes(vec![("POST /v1/key/decrypt/other", json_answer(status, body))]).await;
        let error = conn(server.endpoint.clone()).decrypt(&decrypt("other", b"sealed")).await.expect_err("a refused decrypt");
        assert_eq!(kms_error(&error), expected, "status {status}");
    }

    let broken = fake_kes(vec![("POST /v1/key/decrypt/broken", json_answer(500, json!({ "message": "disk on fire" })))]).await;
    let error = kms_error(&conn(broken.endpoint.clone()).decrypt(&decrypt("broken", b"sealed")).await.expect_err("a failed decrypt"));
    assert_eq!((error.code, error.api_code), (500, "kms:DecryptionFailed"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mac_is_the_answer_of_the_server_or_nothing_at_all() {
    let server = fake_kes(vec![("POST /v1/key/hmac/mykey", json_answer(200, json!({ "hmac": "bWFj" })))]).await;
    let request = MACRequest { name: "mykey".into(), message: b"message".to_vec(), ..Default::default() };
    assert_eq!(conn(server.endpoint.clone()).mac(&request).await.expect("the MAC"), b"mac");

    let cases = [
        (404, json!({ "message": "key does not exist" }), ERR_KEY_NOT_FOUND),
        (403, json!({ "message": "prohibited by policy" }), ERR_PERMISSION),
        (501, json!({ "message": "not implemented" }), ERR_NOT_SUPPORTED),
    ];
    for (status, body, expected) in cases {
        let server = fake_kes(vec![("POST /v1/key/hmac/one", json_answer(status, body))]).await;
        let error = conn(server.endpoint.clone()).mac(&MACRequest { name: "one".into(), ..Default::default() }).await.expect_err("a refused MAC");
        assert_eq!(kms_error(&error), expected, "status {status}");
    }

    let unexpected = fake_kes(vec![("POST /v1/key/hmac/two", json_answer(500, json!({ "message": "disk on fire" })))]).await;
    assert_eq!(conn(unexpected.endpoint.clone()).mac(&MACRequest { name: "two".into(), ..Default::default() }).await.expect("an answer the reference ignores"), Vec::<u8>::new());
}