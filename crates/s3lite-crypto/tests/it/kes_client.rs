//! The KES connection against servers that misbehave: every error status and body shape the client maps, answers that
//! are not what the protocol says, several endpoints, endpoints that are down, and a connection that breaks mid-answer.
use crate::common::{env_with, text};
use super::kes::{connect, failure, serve, start_mock, start_mock_counting};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::Router;
use s3lite_crypto::internal::kms::{self, CreateKeyRequest, DecryptRequest, GenerateKeyRequest, ListRequest, MACRequest};
use s3lite_crypto::kms_go::kes;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn kms_error(error: &anyhow::Error) -> kms::Error {
    s3lite_errkit::find::<_, kms::Error>(error).unwrap_or_else(|| panic!("a kms::Error in `{}`", text(error))).clone()
}

fn api_error(error: &anyhow::Error) -> kes::Error {
    s3lite_errkit::find::<_, kes::Error>(error).unwrap_or_else(|| panic!("a kes::Error in `{}`", text(error))).clone()
}

async fn mock_kms() -> Box<kms::KMS> {
    connect(&start_mock().await).await
}

async fn create(k: &kms::KMS, name: &str) {
    k.create_key(&CreateKeyRequest { name: name.into() }).await.unwrap();
}

fn generate(name: &str) -> GenerateKeyRequest {
    GenerateKeyRequest { name: name.into(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_key_maps_a_forbidden_and_a_failed_request() {
    let k = mock_kms().await;
    let forbidden = k.create_key(&CreateKeyRequest { name: "forbidden".into() }).await.unwrap_err();
    assert_eq!(kms_error(&forbidden), kms::ERR_PERMISSION);
    let broken = k.create_key(&CreateKeyRequest { name: "broken".into() }).await.unwrap_err();
    let error = kms_error(&broken);
    assert_eq!((error.code, error.api_code), (500, "kms:KeyCreationFailed"));
    assert!(error.error().contains("disk on fire"), "the server's message is the cause: {}", error.error());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn generate_key_maps_missing_forbidden_and_failed_requests() {
    let k = mock_kms().await;
    let cases = [("absent", 404, "kms:KeyNotFound"), ("forbidden", 403, "kms:NotAuthorized"), ("broken", 500, "kms:KeyGenerationFailed")];
    for (name, code, api_code) in cases {
        let error = kms_error(&k.generate_key(&mut generate(name)).await.unwrap_err());
        assert_eq!((error.code, error.api_code), (code, api_code), "{name}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decrypt_maps_missing_inauthentic_forbidden_and_failed_requests() {
    let k = mock_kms().await;
    create(&k, "my-key").await;
    let dek = k.generate_key(&mut generate("my-key")).await.unwrap();
    let decrypt = |name: &str, ciphertext: Vec<u8>| DecryptRequest { name: name.into(), ciphertext, ..Default::default() };
    // the mock binds a ciphertext to the context it was generated with: the empty one
    assert_eq!(k.decrypt(&decrypt("my-key", dek.ciphertext.clone())).await.unwrap(), dek.plaintext);
    let cases = [
        ("absent", 404, "kms:KeyNotFound"),
        ("forbidden", 403, "kms:NotAuthorized"),
        ("broken", 500, "kms:DecryptionFailed"),
    ];
    for (name, code, api_code) in cases {
        let error = kms_error(&k.decrypt(&decrypt(name, dek.ciphertext.clone())).await.unwrap_err());
        assert_eq!((error.code, error.api_code), (code, api_code), "{name}");
    }
    let inauthentic = kms_error(&k.decrypt(&decrypt("my-key", b"not the ciphertext".to_vec())).await.unwrap_err());
    assert_eq!(inauthentic, kms::ERR_DECRYPT);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mac_is_computed_by_the_server_and_maps_its_refusals() {
    let k = mock_kms().await;
    create(&k, "my-key").await;
    let mac = |name: &str| MACRequest { name: name.into(), message: b"message".to_vec(), ..Default::default() };
    assert_eq!(k.mac(&mut mac("my-key")).await.unwrap(), b"message|mac");
    assert_eq!(k.mac(&mut mac("")).await.unwrap(), b"message|mac", "the default key is used when the request names none");
    assert_eq!(kms_error(&k.mac(&mut mac("absent")).await.unwrap_err()), kms::ERR_KEY_NOT_FOUND);
    assert_eq!(kms_error(&k.mac(&mut mac("forbidden")).await.unwrap_err()), kms::ERR_PERMISSION);
    assert_eq!(kms_error(&k.mac(&mut mac("unsupported")).await.unwrap_err()), kms::ERR_NOT_SUPPORTED);
    // Any other failure leaves the checksum empty and is not an error: the behaviour of the ported client.
    assert_eq!(k.mac(&mut mac("broken")).await.unwrap(), Vec::<u8>::new());
}

fn forbidding_server() -> Router {
    Router::new().fallback(|| async { failure(StatusCode::FORBIDDEN, "prohibited by policy") })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_forbids_everything_gives_permission_errors() {
    let k = connect(&serve(forbidding_server()).await).await;
    assert_eq!(kms_error(&k.status().await.map(|_| ()).unwrap_err()), kms::ERR_PERMISSION);
    assert_eq!(kms_error(&k.ap_is().await.map(|_| ()).unwrap_err()), kms::ERR_PERMISSION);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn status_of_a_single_endpoint_is_offline_when_it_fails_otherwise() {
    let failing = serve(Router::new().fallback(|| async { failure(StatusCode::SERVICE_UNAVAILABLE, "starting") })).await;
    let state = connect(&failing).await.status().await.unwrap();
    assert_eq!(state.endpoints.get(&failing), Some(&s3lite_admin_types::ITEM_OFFLINE));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failure_status_becomes_a_kes_error_with_the_json_message_or_the_status_reason() {
    let router = Router::new()
        .route("/version", get(|| async { failure(StatusCode::BAD_GATEWAY, "upstream gone") }))
        .route("/v1/api", get(|| async { StatusCode::SERVICE_UNAVAILABLE }));
    let k = connect(&serve(router).await).await;
    let version = api_error(&k.version().await.unwrap_err());
    assert_eq!((version.status, version.message.as_ref()), (502, "upstream gone"), "the JSON message member");
    let listing = kms_error(&k.ap_is().await.unwrap_err());
    assert_eq!((listing.code, listing.api_code), (500, "kms:InternalError"));
    let cause = listing.cause.unwrap();
    assert!(cause.contains("Service Unavailable"), "an empty body is described by the status reason: {cause}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plain_text_error_body_is_the_message_and_redirects_are_not_followed() {
    let router = Router::new()
        .route("/version", get(|| async { (StatusCode::BAD_REQUEST, "  plain text body \n") }))
        .route("/v1/api", get(|| async { (StatusCode::FOUND, [("location", "/elsewhere")], "") }));
    let k = connect(&serve(router).await).await;
    let version = api_error(&k.version().await.unwrap_err());
    assert_eq!((version.status, version.message.as_ref()), (400, "plain text body"));
    let ap_is_cause = kms_error(&k.ap_is().await.unwrap_err()).cause.unwrap();
    assert!(ap_is_cause.contains("Found"), "the redirect is an error carrying the status reason: {ap_is_cause}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn answers_that_are_not_json_are_errors() {
    let router = Router::new()
        .route("/version", get(|| async { "this is not json" }))
        .route("/v1/api", get(|| async { "this is not json" }))
        .route("/v1/key/generate/{name}", post(|| async { "this is not json" }))
        .route("/v1/key/decrypt/{name}", post(|| async { "this is not json" }))
        .route("/v1/key/hmac/{name}", post(|| async { "this is not json" }))
        .route("/v1/key/list/{*pattern}", get(|| async { "this is not json" }));
    let k = connect(&serve(router).await).await;
    assert!(k.version().await.is_err());
    assert!(k.ap_is().await.is_err());
    assert!(k.generate_key(&mut generate("my-key")).await.is_err());
    assert!(k.decrypt(&DecryptRequest { name: "my-key".into(), ..Default::default() }).await.is_err());
    assert!(k.list_keys(&mut ListRequest::default()).await.is_err());
    // the checksum of a failed request is empty (see `mac_is_computed_by_the_server_and_maps_its_refusals`)
    assert_eq!(k.mac(&mut MACRequest { name: "my-key".into(), ..Default::default() }).await.unwrap(), Vec::<u8>::new());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn members_missing_from_an_answer_are_empty_and_bad_base64_is_an_error() {
    let router = Router::new()
        .route("/version", get(|| async { axum::Json(json!({})) }))
        .route("/v1/key/generate/{name}", post(|| async { axum::Json(json!({})) }))
        .route("/v1/key/decrypt/{name}", post(|| async { axum::Json(json!({ "plaintext": "!!!" })) }));
    let k = connect(&serve(router).await).await;
    assert_eq!(k.version().await.unwrap(), "");
    let dek = k.generate_key(&mut generate("my-key")).await.unwrap();
    assert!(dek.plaintext.is_empty() && dek.ciphertext.is_empty());
    let error = k.decrypt(&DecryptRequest { name: "my-key".into(), ..Default::default() }).await.unwrap_err();
    assert!(text(&error).contains("invalid response encoding"), "{}", text(&error));
}

fn key_list_server(body: &'static str) -> Router {
    Router::new().route("/v1/key/list/{*pattern}", get(move || async move { body }))
}

async fn listed(body: &'static str, limit: i64) -> anyhow::Result<(Vec<String>, String)> {
    let k = connect(&serve(key_list_server(body)).await).await;
    k.list_keys(&mut ListRequest { limit, ..Default::default() }).await.map(|(keys, next)| (keys.into_iter().map(|key| key.name).collect(), next))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn key_names_are_read_from_json_lines_or_from_a_json_array() {
    let lines = "{\"name\":\"b\"}\n\n  {\"name\":\"a\"}\n{\"other\":1}\n";
    assert_eq!(listed(lines, 0).await.unwrap(), (vec!["a".to_string(), "b".to_string()], String::new()));
    let array = r#"[{"name":"c"},{"name":"a"},{"nameless":true}]"#;
    assert_eq!(listed(array, 0).await.unwrap(), (vec!["a".to_string(), "c".to_string()], String::new()));
    assert!(listed("[{\"name\": ", 0).await.is_err(), "a broken array");
    assert!(listed("{\"name\":\"a\"}\nnot json\n", 0).await.is_err(), "a broken line");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_limit_pages_the_sorted_names_and_names_where_to_continue() {
    let names = "{\"name\":\"c\"}\n{\"name\":\"a\"}\n{\"name\":\"b\"}\n";
    assert_eq!(listed(names, 2).await.unwrap(), (vec!["a".to_string(), "b".to_string()], "c".to_string()));
    assert_eq!(listed(names, 3).await.unwrap().1, "", "the limit equals the number of names: nothing to continue");
    assert_eq!(listed(names, 10).await.unwrap().0.len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_error_line_in_the_listing_is_a_server_failure_unless_its_message_is_empty() {
    let error = listed("{\"name\":\"a\"}\n{\"error\":\"disk on fire\"}\n", 0).await.unwrap_err();
    let api = api_error(&error);
    assert_eq!((api.status, api.message.as_ref()), (500, "disk on fire"));
    assert_eq!(listed("{\"name\":\"a\",\"error\":\"\"}\n", 0).await.unwrap().0, vec!["a".to_string()]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn requests_try_the_next_endpoint_when_one_is_down() {
    let live = start_mock().await;
    let dead = "http://127.0.0.1:1";
    for endpoints in [format!("{dead},{live}"), format!("{live},{dead}"), format!("{dead},{dead},{live}")] {
        let k = connect(&endpoints).await;
        for _ in 0..4 {
            assert_eq!(k.version().await.unwrap(), "mock-1", "{endpoints}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn when_every_endpoint_is_down_the_last_connection_error_is_reported() {
    let k = connect("http://127.0.0.1:1,http://127.0.0.1:2").await;
    let error = k.version().await.unwrap_err();
    let connection = kes::is_conn_error(&error).expect("a connection error");
    assert!(connection.host.starts_with("http://127.0.0.1:"), "{}", connection.host);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_list_of_blank_endpoints_has_nowhere_to_send_requests() {
    let k = connect(" , ").await;
    assert_eq!(k.version().await.unwrap_err().to_string(), "kes: no endpoint provided");
}

/// A server that promises a 100 byte body, sends 3 bytes and hangs up.
async fn truncating_server() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).await;
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nContent-Type: application/json\r\n\r\n{\"v").await.unwrap();
        }
    });
    format!("http://{address}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_that_breaks_while_the_answer_is_read_is_an_error_not_a_partial_answer() {
    let k = connect(&truncating_server().await).await;
    let error = k.version().await.unwrap_err();
    assert!(kes::is_conn_error(&error).is_none(), "the server was reached: {}", text(&error));
    assert!(s3lite_errkit::find::<_, kes::Error>(&error).is_none(), "{}", text(&error));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_default_key_is_described_periodically_until_the_connection_is_cancelled() {
    use std::sync::atomic::Ordering;
    let mock = start_mock_counting().await;
    let _env = env_with(&[("S3LITE_KMS_KES_ENDPOINT", &mock.endpoint), ("S3LITE_KMS_KES_KEY_NAME", "my-key"), ("S3LITE_KMS_KES_API_KEY", &super::kes::api_key())]);
    let cancel = tokio_util::sync::CancellationToken::new();
    let _k = kms::open_connection(cancel.clone(), None).await.unwrap();
    assert_eq!(mock.describes.load(Ordering::SeqCst), 0, "the first refresh comes one period after the connection");
    tokio::time::sleep(std::time::Duration::from_millis(10_800)).await;
    assert_eq!(mock.describes.load(Ordering::SeqCst), 1, "one describe request per 10 second period");
    cancel.cancel();
    tokio::time::sleep(std::time::Duration::from_millis(10_300)).await;
    assert_eq!(mock.describes.load(Ordering::SeqCst), 1, "a cancelled connection stops refreshing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn listing_keys_on_a_server_that_forbids_it_is_an_error() {
    let k = connect(&serve(forbidding_server()).await).await;
    let error = k.list_keys(&mut ListRequest::default()).await.unwrap_err();
    assert_eq!(api_error(&error).message, kes::ERR_NOT_ALLOWED.message);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_generated_data_key_with_bad_base64_in_either_member_is_an_error() {
    for body in [json!({ "plaintext": "!!!" }), json!({ "plaintext": "", "ciphertext": "!!!" })] {
        let answer = body.clone();
        let router = Router::new().route("/v1/key/generate/{name}", post(move || async move { axum::Json(answer) }));
        let k = connect(&serve(router).await).await;
        let error = k.generate_key(&mut generate("my-key")).await.unwrap_err();
        assert_eq!(kms_error(&error).api_code, "kms:KeyGenerationFailed", "{body}");
        assert!(kms_error(&error).error().contains("invalid response encoding"), "{body}");
    }
}
