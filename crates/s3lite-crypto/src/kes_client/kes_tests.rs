//! The KES REST client against a KES server on loopback: what the client sends for every API call, and how it reads
//! an answer of the protocol, an error status, a body that is not what the protocol says and an endpoint that is
//! not there. The server is a double of the external KES, not of s3.lite.
use super::*;
use crate::internal::kms::tls::Certificate;
use crate::kes_client::kes_impl::KesHttp;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::TcpListener;

/// One answer of the fake KES: an HTTP status and a body.
#[derive(Clone)]
pub(crate) struct Answer {
    status: u16,
    body: String,
}

pub(crate) fn json_answer(status: u16, value: Value) -> Answer {
    Answer { status, body: value.to_string() }
}

pub(crate) fn text_answer(status: u16, body: &str) -> Answer {
    Answer { status, body: body.to_string() }
}

/// A request the fake KES answered.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Seen {
    pub method: String,
    pub target: String,
    pub body: String,
}

/// The fake KES: the endpoint to dial and every request it answered, in order.
pub(crate) struct FakeKes {
    pub endpoint: String,
    pub seen: Arc<Mutex<Vec<Seen>>>,
}

impl FakeKes {
    /// The requests this server answered.
    pub fn requests(&self) -> Vec<Seen> {
        self.seen.lock().expect("the request log").clone()
    }
}

/// One line of a request, trimmed; None when the peer hung up.
async fn read_line(reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>) -> Option<String> {
    let mut line = String::new();
    match reader.read_line(&mut line).await {
        Ok(0) => None,
        Ok(_) => Some(line.trim_end().to_string()),
        Err(_) => None,
    }
}

/// Serves the answers keyed by their `METHOD /path` on a free port; every other request gets a 404.
pub(crate) async fn fake_kes(answers: Vec<(&str, Answer)>) -> FakeKes {
    let answers: HashMap<String, Answer> = answers.into_iter().map(|(target, answer)| (target.to_string(), answer)).collect();
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let endpoint = format!("http://{}", listener.local_addr().expect("the address of the fake KES"));
    let seen: Arc<Mutex<Vec<Seen>>> = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else { return };
            let answers = answers.clone();
            let seen = log.clone();
            tokio::spawn(async move {
                let (reader, mut writer) = socket.into_split();
                let mut reader = BufReader::new(reader);
                let Some(request_line) = read_line(&mut reader).await else { return };
                let mut words = request_line.split(' ');
                let (Some(method), Some(target)) = (words.next(), words.next()) else { return };
                let mut length = 0usize;
                loop {
                    let Some(line) = read_line(&mut reader).await else { return };
                    if line.is_empty() {
                        break;
                    }
                    if line.len() > 15 && line[..15].eq_ignore_ascii_case("content-length:") {
                        length = line[15..].trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0u8; length];
                if reader.read_exact(&mut body).await.is_err() {
                    return;
                }
                let answer = answers.get(&format!("{method} {target}")).cloned().unwrap_or_else(|| json_answer(404, json!({ "message": "key does not exist" })));
                seen.lock().expect("the request log").push(Seen { method: method.to_string(), target: target.to_string(), body: String::from_utf8_lossy(&body).to_string() });
                let reason = http::StatusCode::from_u16(answer.status).ok().and_then(|status| status.canonical_reason()).unwrap_or("");
                let head = format!("HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", answer.status, reason, answer.body.len());
                if writer.write_all(head.as_bytes()).await.is_err() {
                    return;
                }
                let _ = writer.write_all(answer.body.as_bytes()).await;
            });
        }
    });
    FakeKes { endpoint, seen }
}

/// A KES server that hangs up without answering anything.
async fn broken_kes() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let endpoint = format!("http://{}", listener.local_addr().expect("the address of the broken KES"));
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else { return };
            drop(socket);
        }
    });
    endpoint
}

/// An endpoint of a port nobody listens on.
async fn closed_endpoint() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let endpoint = format!("http://{}", listener.local_addr().expect("the address of the closed port"));
    drop(listener);
    endpoint
}

/// A client of the KES servers at `endpoints`, authenticating with a generated API-key certificate.
pub(crate) fn client_for(endpoints: Vec<String>) -> Client {
    let certificate: Certificate = crate::kes_client::kes_impl::generate_certificate(&[7u8; 32]);
    Client::new(endpoints, KesHttp::new(Vec::new(), Box::new(move || certificate.clone())))
}

/// The endpoint of a running fake, as a single-element list.
fn endpoint_of(server: &FakeKes) -> Vec<String> {
    vec![server.endpoint.clone()]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn version_reads_the_version_member_and_an_absent_one_is_empty() {
    let server = fake_kes(vec![("GET /version", json_answer(200, json!({ "version": "mock-1", "commit": "abc" })))]).await;
    let client = client_for(endpoint_of(&server));
    assert_eq!(client.version().await.expect("the version"), "mock-1");
    assert_eq!(server.requests(), vec![Seen { method: "GET".into(), target: "/version".into(), body: String::new() }]);

    let no_member = fake_kes(vec![("GET /version", json_answer(200, json!({ "commit": "abc" })))]).await;
    assert_eq!(client_for(endpoint_of(&no_member)).version().await.expect("a version-less answer"), "");

    let not_json = fake_kes(vec![("GET /version", text_answer(200, "mock-1"))]).await;
    let error = client_for(endpoint_of(&not_json)).version().await.expect_err("a body that is not JSON");
    assert!(error.to_string().contains("expected value"), "the decode error is kept: {error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn status_succeeds_only_when_the_server_answers_ok() {
    let online = fake_kes(vec![("GET /v1/status", json_answer(200, json!({ "version": "mock-1" })))]).await;
    assert!(client_for(endpoint_of(&online)).status().await.is_ok());

    let forbidden = fake_kes(vec![("GET /v1/status", json_answer(403, json!({ "message": "prohibited by policy" })))]).await;
    let error = client_for(endpoint_of(&forbidden)).status().await.expect_err("a forbidden status");
    assert!(s3lite_errkit::has(&error, &ERR_NOT_ALLOWED), "the server's 403 is the sentinel error: {error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn api_reads_every_entry_of_the_answer_including_an_empty_one() {
    let server = fake_kes(vec![(
        "GET /v1/api",
        json_answer(
            200,
            json!([
                { "method": "GET", "path": "/version", "max_body": 0, "timeout": 15_000_000_000u64 },
                { "method": "POST", "path": "/v1/key/create/{name}", "max_body": 1_000_000, "timeout": 1_000u64 },
                {}
            ]),
        ),
    )])
    .await;
    let apis = client_for(endpoint_of(&server)).ap_is().await.expect("the API list");
    assert_eq!(apis.len(), 3);
    assert_eq!((apis[0].method.as_str(), apis[0].path.as_str(), apis[0].max_body, apis[0].timeout), ("GET", "/version", 0, Duration::from_nanos(15_000_000_000)));
    assert_eq!((apis[1].method.as_str(), apis[1].path.as_str(), apis[1].max_body), ("POST", "/v1/key/create/{name}", 1_000_000));
    assert_eq!((apis[2].method.as_str(), apis[2].path.as_str(), apis[2].max_body, apis[2].timeout), ("", "", 0, Duration::ZERO), "an entry without members is an empty API");

    let not_an_array = fake_kes(vec![("GET /v1/api", json_answer(200, json!({ "message": "no api list" })))]).await;
    assert!(client_for(endpoint_of(&not_an_array)).ap_is().await.expect("an answer that is not an array").is_empty(), "an answer that is not an array is no API");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_and_describe_a_key_put_the_escaped_name_into_the_path() {
    let server = fake_kes(vec![("POST /v1/key/create/my%2Dkey", json_answer(200, json!({}))), ("GET /v1/key/describe/my%2Dkey", json_answer(200, json!({})))]).await;
    let client = client_for(endpoint_of(&server));
    client.create_key("my-key").await.expect("created");
    client.describe_key("my-key").await.expect("described");
    assert_eq!(server.requests(), vec![
        Seen { method: "POST".into(), target: "/v1/key/create/my%2Dkey".into(), body: String::new() },
        Seen { method: "GET".into(), target: "/v1/key/describe/my%2Dkey".into(), body: String::new() },
    ], "a key name is percent-encoded into the path");

    let exists = fake_kes(vec![("POST /v1/key/create/one", json_answer(400, json!({ "message": "key already exists" })))]).await;
    let error = client_for(endpoint_of(&exists)).create_key("one").await.expect_err("a duplicate key");
    assert!(s3lite_errkit::has(&error, &ERR_KEY_EXISTS), "the server's 400 is the sentinel error: {error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn list_keys_sorts_the_names_and_cuts_the_answer_at_the_limit() {
    let lines = format!("{{\"name\":\"b\"}}\n\n{{\"name\":\"a\"}}\n{{\"name\":\"c\"}}\n");
    let server = fake_kes(vec![("GET /v1/key/list/pref*", text_answer(200, &lines))]).await;
    let (names, continue_at) = client_for(endpoint_of(&server)).list_keys("pref", 2).await.expect("three names, two asked for");
    assert_eq!(names, vec!["a".to_string(), "b".to_string()]);
    assert_eq!(continue_at, "c", "the next page starts at the first name that was cut");
    assert_eq!(server.requests(), vec![Seen { method: "GET".into(), target: "/v1/key/list/pref*".into(), body: String::new() }]);

    let no_limit = fake_kes(vec![("GET /v1/key/list/*", json_answer(200, json!([{ "name": "z" }, { "name": "y" }, {}]))) ]).await;
    let (names, continue_at) = client_for(endpoint_of(&no_limit)).list_keys("", 0).await.expect("a JSON array answer");
    assert_eq!(names, vec!["y".to_string(), "z".to_string()], "an array answer is read too, and 0 means no limit");
    assert_eq!(continue_at, "");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_key_line_that_carries_an_error_or_is_not_json_refuses_the_list() {
    let refused = fake_kes(vec![("GET /v1/key/list/*", text_answer(200, "{\"name\":\"a\",\"error\":\"disk on fire\"}\n"))]).await;
    let error = client_for(endpoint_of(&refused)).list_keys("", 0).await.expect_err("a line that reports a server error");
    let api = s3lite_errkit::find::<_, Error>(&error).expect("an API error");
    assert_eq!((api.status, &*api.message), (500, "disk on fire"), "the server's message becomes the error");

    let not_json = fake_kes(vec![("GET /v1/key/list/*", text_answer(200, "key-a\n"))]).await;
    assert!(client_for(endpoint_of(&not_json)).list_keys("", 0).await.is_err(), "a line that is not JSON is an error");

    let nameless = fake_kes(vec![("GET /v1/key/list/*", text_answer(200, "{\"error\":\"\"}\n"))]).await;
    let (names, _) = client_for(endpoint_of(&nameless)).list_keys("", 0).await.expect("a line without a name");
    assert_eq!(names, Vec::<String>::new(), "a line with neither a name nor an error names nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn generate_key_sends_the_base64_context_and_reads_both_members() {
    let server = fake_kes(vec![("POST /v1/key/generate/mykey", json_answer(200, json!({ "plaintext": b64(b"plain"), "ciphertext": b64(b"cipher") })))]).await;
    let dek = client_for(endpoint_of(&server)).generate_key("mykey", b"context").await.expect("a DEK");
    assert_eq!((dek.plaintext.as_slice(), dek.ciphertext.as_slice()), (b"plain".as_slice(), b"cipher".as_slice()));
    let seen = server.requests();
    assert_eq!(seen.len(), 1);
    let payload: Value = serde_json::from_str(&seen[0].body).expect("the request body is JSON");
    assert_eq!(payload["context"], json!(b64(b"context")), "the context travels base64 encoded");

    let broken = fake_kes(vec![("POST /v1/key/generate/mykey", json_answer(200, json!({ "plaintext": "not base64!!", "ciphertext": "" })))]).await;
    let error = client_for(endpoint_of(&broken)).generate_key("mykey", b"").await.expect_err("a ciphertext that is not base64");
    assert!(error.to_string().starts_with("kes: invalid response encoding: "), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decrypt_sends_the_ciphertext_and_the_context() {
    let server = fake_kes(vec![("POST /v1/key/decrypt/mykey", json_answer(200, json!({ "plaintext": b64(b"secret") })))]).await;
    let plaintext = client_for(endpoint_of(&server)).decrypt("mykey", b"sealed", b"context").await.expect("the plaintext");
    assert_eq!(plaintext, b"secret");
    let payload: Value = serde_json::from_str(&server.requests()[0].body).expect("the request body is JSON");
    assert_eq!(payload, json!({ "ciphertext": b64(b"sealed"), "context": b64(b"context") }));

    let empty = fake_kes(vec![("POST /v1/key/decrypt/mykey", json_answer(200, json!({})))]).await;
    assert_eq!(client_for(endpoint_of(&empty)).decrypt("mykey", b"", b"").await.expect("an answer without a plaintext"), Vec::<u8>::new());

    let inauthentic = fake_kes(vec![("POST /v1/key/decrypt/mykey", json_answer(400, json!({ "message": "decryption failed: ciphertext is not authentic" })))]).await;
    let error = client_for(endpoint_of(&inauthentic)).decrypt("mykey", b"", b"").await.expect_err("an inauthentic ciphertext");
    assert!(s3lite_errkit::has(&error, &ERR_DECRYPT), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hmac_reads_the_hmac_member_of_the_answer() {
    let server = fake_kes(vec![("POST /v1/key/hmac/mykey", json_answer(200, json!({ "hmac": b64(b"mac") })))]).await;
    let mac = client_for(endpoint_of(&server)).hmac("mykey", b"message").await.expect("the MAC");
    assert_eq!(mac, b"mac");
    let payload: Value = serde_json::from_str(&server.requests()[0].body).expect("the request body is JSON");
    assert_eq!(payload, json!({ "message": b64(b"message") }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_endpoint_that_is_not_there_is_a_connection_error() {
    let closed = closed_endpoint().await;
    let error = client_for(vec![closed.clone()]).version().await.expect_err("nothing listens on that port");
    let conn = is_conn_error(&error).expect("a connection error, not an API error");
    assert_eq!(conn.host, closed);
    assert!(error.to_string().starts_with("kes: failed to connect to '"), "{error}");

    let hung_up = broken_kes().await;
    let error = client_for(vec![hung_up]).version().await.expect_err("the server hangs up");
    assert!(is_conn_error(&error).is_some(), "a server that hangs up is unreachable too");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_first_endpoint_that_answers_is_used_and_no_endpoint_refuses_the_call() {
    let server = fake_kes(vec![("GET /version", json_answer(200, json!({ "version": "mock-1" })))]).await;
    let dead = closed_endpoint().await;
    for order in [vec![dead.clone(), server.endpoint.clone()], vec![server.endpoint.clone(), dead]] {
        assert_eq!(client_for(order).version().await.expect("the live endpoint answers"), "mock-1");
    }

    let error = client_for(Vec::new()).version().await.expect_err("no endpoint at all");
    assert_eq!(error.to_string(), "kes: no endpoint provided");
}

#[test]
fn an_api_key_becomes_a_client_certificate() {
    let key = parse_api_key(&format!("kes:v1:{}", b64(&[[0u8].as_slice(), &[3u8; 64]].concat()))).expect("a valid API key");
    let certificate = generate_certificate(&key);
    assert_eq!(certificate.certificate.len(), 1, "one self-signed certificate");
    assert_eq!(certificate.private_key.len(), 48, "a PKCS#8 Ed25519 private key");
    assert!(parse_api_key("kes:v1:nope").is_err(), "an API key that is not base64 is refused");
}

#[test]
fn a_connection_error_names_the_host_and_the_reason() {
    let error = ConnError { host: "https://kes.example".into(), err: "connection refused".into() };
    assert_eq!(error.to_string(), "kes: failed to connect to 'https://kes.example': connection refused");
    let wrapped = anyhow::Error::new(error).context("while listing keys");
    let found = is_conn_error(&wrapped).expect("found through the context");
    assert_eq!(found.host, "https://kes.example");
    assert!(is_conn_error(&anyhow::Error::new(ERR_KEY_NOT_FOUND.clone())).is_none(), "an API error is not a connection error");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn describe_key_succeeds_only_for_a_key_the_client_may_access() {
    let server = fake_kes(vec![("GET /v1/key/describe/mykey", json_answer(200, json!({ "name": "mykey" })))]).await;
    client_for(endpoint_of(&server)).describe_key("mykey").await.expect("the key exists and is accessible");
    assert_eq!(server.requests(), vec![Seen { method: "GET".into(), target: "/v1/key/describe/mykey".into(), body: String::new() }]);

    let missing = fake_kes(Vec::new()).await;
    let error = client_for(endpoint_of(&missing)).describe_key("mykey").await.expect_err("the key is not there");
    assert!(s3lite_errkit::has(&error, &ERR_KEY_NOT_FOUND), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_failure_is_an_api_error_for_the_api_list_and_the_key_list() {
    let server = fake_kes(vec![("GET /v1/api", text_answer(500, "")), ("GET /v1/key/list/*", text_answer(500, ""))]).await;
    let client = client_for(endpoint_of(&server));
    let error = client.ap_is().await.expect_err("the API list failed");
    assert_eq!(error.downcast_ref::<Error>().expect("an API error").status, 500, "the status of the server is kept");
    let error = client.list_keys("", 0).await.expect_err("the key list failed");
    assert_eq!(error.downcast_ref::<Error>().expect("an API error").status, 500);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_body_that_is_not_json_fails_the_answer_of_generate_decrypt_hmac_and_the_api_list() {
    let server = fake_kes(vec![
        ("POST /v1/key/generate/mykey", text_answer(200, "gateway said no")),
        ("POST /v1/key/decrypt/mykey", text_answer(200, "gateway said no")),
        ("POST /v1/key/hmac/mykey", text_answer(200, "gateway said no")),
        ("GET /v1/api", text_answer(200, "gateway said no")),
    ])
    .await;
    let client = client_for(endpoint_of(&server));
    for error in [
        client.generate_key("mykey", b"").await.expect_err("a DEK answer must be JSON"),
        client.decrypt("mykey", b"", b"").await.expect_err("a plaintext answer must be JSON"),
        client.hmac("mykey", b"").await.expect_err("a MAC answer must be JSON"),
        client.ap_is().await.expect_err("the API list answer must be JSON"),
    ] {
        assert!(error.to_string().contains("expected value"), "the decode error is kept: {error}");
        assert!(s3lite_errkit::find::<_, Error>(&error).is_none(), "a body that is not JSON is not an API error");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_truncated_json_array_and_a_ciphertext_that_is_not_base64_are_errors() {
    let truncated = fake_kes(vec![("GET /v1/key/list/*", text_answer(200, "[{\"name\":"))]).await;
    let error = client_for(endpoint_of(&truncated)).list_keys("", 0).await.expect_err("the array is cut short");
    assert!(error.to_string().contains("EOF while parsing"), "the decode error is kept: {error}");

    let broken = fake_kes(vec![("POST /v1/key/generate/mykey", json_answer(200, json!({ "plaintext": b64(b"dek"), "ciphertext": "not base64!!" })))]).await;
    let error = client_for(endpoint_of(&broken)).generate_key("mykey", b"").await.expect_err("the ciphertext is not base64");
    assert!(error.to_string().starts_with("kes: invalid response encoding: "), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_limit_above_the_number_of_names_truncates_nothing() {
    let server = fake_kes(vec![("GET /v1/key/list/*", json_answer(200, json!([{"name": "b"}, {"name": "a"}])))]).await;
    assert_eq!(
        client_for(endpoint_of(&server)).list_keys("", 5).await.expect("two names, a limit of five"),
        (vec!["a".to_string(), "b".to_string()], String::new()),
        "the names are sorted and nothing is carried over"
    );
}
