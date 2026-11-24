//! The REST client where it meets a client that is closed while it reconnects, a URL without a port and a request body
//! that cannot be read for the transport.
use anyhow::anyhow;
use s3lite_http::internal::rest;
use s3lite_http::internal::rest::{RestCall, RoundTripper};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

struct Refusing;

#[async_trait::async_trait]
impl RoundTripper for Refusing {
    async fn round_trip(&self, _request: rest::HttpRequest) -> anyhow::Result<rest::HttpResponse> {
        Err(anyhow!("connection refused"))
    }
}

#[tokio::test]
async fn a_url_without_a_port_names_just_its_host() {
    let client = Arc::new(rest::new_client(&url::Url::parse("http://node1/base").unwrap(), Arc::new(Refusing), None));
    let no_values: HashMap<String, Vec<String>> = HashMap::new();
    assert!(client.call(&CancellationToken::new(), RestCall::new("x", &no_values)).await.is_err());
    assert!(client.is_online(), "without a health check there is no offline state");
}

/// Answers every request with the status.
struct Status(u16);

#[async_trait::async_trait]
impl RoundTripper for Status {
    async fn round_trip(&self, _request: rest::HttpRequest) -> anyhow::Result<rest::HttpResponse> {
        Ok(rest::HttpResponse {
            status: format!("{} status", self.0),
            status_code: self.0,
            header: http::HeaderMap::new(),
            body: Box::new(rest::NopCloser(std::io::Cursor::new(b"answer".to_vec()))),
        })
    }
}

#[tokio::test]
async fn an_answer_other_than_precondition_failed_leaves_a_client_with_a_health_check_online_and_a_client_without_metrics_hands_out_the_plain_body() {
    let mut checked = rest::new_client(&url::Url::parse("http://node1:9000").unwrap(), Arc::new(Status(500)), None);
    checked.health_check_fn = Some(Arc::new(|| Box::pin(async { true })));
    let checked = Arc::new(checked);
    let no_values: HashMap<String, Vec<String>> = HashMap::new();
    assert!(checked.call(&CancellationToken::new(), RestCall::new("x", &no_values)).await.is_err());
    assert!(checked.is_online(), "a server error is no network failure");
    let mut quiet = rest::new_client(&url::Url::parse("http://node1:9000").unwrap(), Arc::new(Status(200)), None);
    quiet.no_metrics = true;
    let quiet = Arc::new(quiet);
    let mut body = quiet.call(&CancellationToken::new(), RestCall::new("x", &no_values)).await.unwrap();
    let mut text = String::new();
    std::io::Read::read_to_string(&mut body, &mut text).unwrap();
    assert_eq!(text, "answer");
}

#[tokio::test]
async fn a_client_closed_during_its_reconnect_stays_closed_when_the_check_succeeds() {
    let mut client = rest::new_client(&url::Url::parse("http://deadnode:9000").unwrap(), Arc::new(Refusing), None);
    let slot: Arc<OnceLock<Weak<rest::Client>>> = Arc::default();
    let checks = Arc::new(AtomicUsize::new(0));
    let (check_slot, check_count) = (slot.clone(), checks.clone());
    client.health_check_fn = Some(Arc::new(move || {
        check_count.fetch_add(1, Ordering::SeqCst);
        if let Some(live) = check_slot.get().and_then(Weak::upgrade) {
            live.close();
        }
        Box::pin(async { true })
    }));
    let client = Arc::new(client);
    slot.set(Arc::downgrade(&client)).unwrap();
    let no_values: HashMap<String, Vec<String>> = HashMap::new();
    assert!(client.call(&CancellationToken::new(), RestCall::new("x", &no_values)).await.is_err());
    let until = Instant::now() + Duration::from_secs(15);
    while checks.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < until, "the health check never ran");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!client.is_online(), "a closed client is not brought back online");
}

struct Unreadable;

impl std::io::Read for Unreadable {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("body failed"))
    }
}

impl s3lite_kernel::internal::ioutil::IoCloser for Unreadable {
    fn close(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_request_body_that_cannot_be_read_fails_the_request_of_the_reqwest_adapter() {
    let request = rest::HttpRequest {
        method: "POST".to_string(),
        url: url::Url::parse("http://127.0.0.1:1/x").unwrap(),
        proto: "HTTP/1.1".to_string(),
        proto_major: 1,
        proto_minor: 1,
        header: http::HeaderMap::new(),
        body: Some(Box::new(Unreadable)),
        get_body: None,
        content_length: -1,
        host: String::new(),
        ctx: CancellationToken::new(),
        deadline: None,
    };
    let error = reqwest::Client::new().round_trip(request).await.err().unwrap();
    assert_eq!(error.to_string(), "body failed");
}
