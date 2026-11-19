//! The REST client (internode RPC): request construction, error mapping, offline marking, health-check recovery,
//! and the logging hooks, against a fake `RoundTripper` and (for the transport adapters) a real in-process server.
use crate::common::{app, header_of, reply, serve};
use anyhow::{anyhow, Result};
use s3lite_http::internal::rest::{self, HttpRequest, HttpResponse, RequestBody, RestCall, RoundTripper};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// What the fake transport saw of one request.
#[derive(Debug, Clone)]
struct Seen {
    method: String,
    url: String,
    auth: Option<String>,
    stamp: Option<String>,
    body: Vec<u8>,
    content_length: i64,
}

type Answer = Box<dyn Fn(usize) -> Result<(u16, Vec<u8>)> + Send + Sync>;

struct Fake {
    seen: parking_lot::Mutex<Vec<Seen>>,
    answer: Answer,
}

#[async_trait::async_trait]
impl RoundTripper for Fake {
    async fn round_trip(&self, mut request: HttpRequest) -> Result<HttpResponse> {
        let mut body = Vec::new();
        if let Some(test_body) = request.body.as_mut() {
            test_body.read_to_end(&mut body)?;
        }
        let hdr = |k: &str| request.header.get(k).map(|value| value.to_str().unwrap().to_string());
        let n = {
            let mut seen = self.seen.lock();
            seen.push(Seen {
                method: request.method.clone(),
                url: request.url.to_string(),
                auth: hdr("Authorization"),
                stamp: hdr("X-Minio-Time"),
                body,
                content_length: request.content_length,
            });
            seen.len()
        };
        let (code, data) = (self.answer)(n)?;
        Ok(HttpResponse {
            status: format!("{code} status"),
            status_code: code,
            header: http::HeaderMap::new(),
            body: Box::new(rest::NopCloser(Cursor::new(data))),
        })
    }
}

fn fake(answer: impl Fn(usize) -> Result<(u16, Vec<u8>)> + Send + Sync + 'static) -> Arc<Fake> {
    Arc::new(Fake { seen: Default::default(), answer: Box::new(answer) })
}

fn client(f: &Arc<Fake>, base: &str) -> rest::Client {
    rest::new_client(&url::Url::parse(base).unwrap(), f.clone(), None)
}

fn no_values() -> HashMap<String, Vec<String>> {
    HashMap::new()
}

fn read_all(mut body: Box<dyn s3lite_kernel::internal::ioutil::IoReadCloser + Send>) -> String {
    let mut dir = String::new();
    body.read_to_string(&mut dir).unwrap();
    dir
}

#[tokio::test]
async fn call_posts_to_the_joined_path_with_the_sorted_query() {
    let f = fake(|_| Ok((200, b"pong".to_vec())));
    let dir = Arc::new(client(&f, "http://node1:9000/base/"));
    let mut test_no_values = no_values();
    test_no_values.insert("b".into(), vec!["x y".into()]);
    test_no_values.insert("a".into(), vec!["1".into(), "2".into()]);
    let out = dir.call(&CancellationToken::new(), RestCall::new("v1/ping", &test_no_values)).await.unwrap();
    assert_eq!(read_all(out), "pong");
    let seen = f.seen.lock()[0].clone();
    assert_eq!(seen.method, "POST");
    assert_eq!(seen.url, "http://node1:9000/base/v1/ping?a=1&a=2&b=x+y");
}

#[tokio::test]
async fn call_with_http_method_uses_the_given_verb_and_sends_the_body() {
    let f = fake(|_| Ok((200, Vec::new())));
    let dir = Arc::new(client(&f, "http://node1:9000"));
    let body = RequestBody::Buffer(bytes::Bytes::from_static(b"payload"));
    dir.call_with_http_method(&CancellationToken::new(), "PUT", RestCall::new("/obj", &no_values()).with_body(Some(body), -1)).await.unwrap();
    let seen = f.seen.lock()[0].clone();
    assert_eq!((seen.method.as_str(), seen.url.as_str()), ("PUT", "http://node1:9000/obj"));
    assert_eq!(seen.body, b"payload");
    assert_eq!(seen.content_length, 7);
}

#[tokio::test]
async fn an_explicit_length_overrides_the_buffer_length_for_streams() {
    let f = fake(|_| Ok((200, Vec::new())));
    let dir = Arc::new(client(&f, "http://node1:9000"));
    let stream = RequestBody::Reader(Box::new(rest::NopCloser(Cursor::new(b"0123456789".to_vec()))));
    dir.call(&CancellationToken::new(), RestCall::new("/up", &no_values()).with_body(Some(stream), 10)).await.unwrap();
    let seen = f.seen.lock()[0].clone();
    assert_eq!(seen.content_length, 10);
    assert_eq!(seen.body, b"0123456789");
}

#[tokio::test]
async fn requests_carry_a_bearer_token_from_the_auth_callback_and_a_nanosecond_timestamp() {
    let f = fake(|_| Ok((200, Vec::new())));
    let auth: Arc<dyn Fn() -> String + Send + Sync> = Arc::new(|| "tok-123".to_string());
    let dir = Arc::new(rest::new_client(&url::Url::parse("http://n:1").unwrap(), f.clone(), Some(auth)));
    dir.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.unwrap();
    let seen = f.seen.lock()[0].clone();
    assert_eq!(seen.auth.as_deref(), Some("Bearer tok-123"));
    let ns: i64 = seen.stamp.unwrap().parse().unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as i64;
    assert!((now - ns).abs() < 60_000_000_000, "X-Minio-Time is not the current time in ns: {ns} vs {now}");
}

#[tokio::test]
async fn no_auth_callback_means_no_authorization_header() {
    let f = fake(|_| Ok((200, Vec::new())));
    let dir = Arc::new(client(&f, "http://n:1"));
    dir.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.unwrap();
    assert_eq!(f.seen.lock()[0].auth, None);
}

#[tokio::test]
async fn a_non_200_answer_becomes_an_error_carrying_the_body() {
    let f = fake(|_| Ok((403, b"access denied".to_vec())));
    let dir = Arc::new(client(&f, "http://n:1"));
    let error = dir.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.err().unwrap();
    assert_eq!(error.to_string(), "access denied");
    assert!(dir.is_online(), "an application error does not take the peer offline");
}

#[tokio::test]
async fn a_non_200_answer_without_a_body_reports_the_status_line() {
    let f = fake(|_| Ok((500, Vec::new())));
    let dir = Arc::new(client(&f, "http://n:1"));
    let error = dir.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.err().unwrap();
    assert_eq!(error.to_string(), "500 status");
}

#[tokio::test]
async fn an_error_body_is_cut_at_max_err_response_size() {
    let f = fake(|_| Ok((400, b"0123456789".to_vec())));
    let mut test_client = client(&f, "http://n:1");
    test_client.max_err_response_size = 4;
    let error = Arc::new(test_client).call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.err().unwrap();
    assert_eq!(error.to_string(), "0123");
}

#[tokio::test]
async fn a_closed_client_refuses_calls_without_touching_the_transport() {
    let f = fake(|_| Ok((200, Vec::new())));
    let dir = Arc::new(client(&f, "http://n:1"));
    dir.close();
    assert!(!dir.is_online());
    let error = dir.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.err().unwrap();
    let ne = error.downcast_ref::<rest::NetworkError>().expect("a NetworkError");
    assert_eq!(ne.error(), rest::ERR_CLIENT_CLOSED);
    assert!(f.seen.lock().is_empty());
}

#[tokio::test]
async fn a_transport_error_is_a_network_error_and_without_health_check_the_client_stays_online() {
    let f = fake(|_| Err(anyhow!("connection refused")));
    let dir = Arc::new(client(&f, "http://n:1"));
    let error = dir.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.err().unwrap();
    let ne = error.downcast_ref::<rest::NetworkError>().expect("a NetworkError");
    assert!(ne.unwrap().to_string().contains("connection refused"));
    assert!(dir.is_online(), "without HealthCheckFn there is no offline state");
}

fn health_client(f: &Arc<Fake>, checks: Arc<AtomicUsize>, succeed_from: usize) -> Arc<rest::Client> {
    let mut test_client = client(f, "http://deadnode:9000");
    test_client.health_check_fn = Some(Arc::new(move || {
        let n = checks.fetch_add(1, Ordering::SeqCst) + 1;
        Box::pin(async move { n >= succeed_from })
    }));
    Arc::new(test_client)
}

async fn wait_until(mut cond: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(15);
    while !cond() {
        assert!(Instant::now() < until, "condition not reached in time");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_network_failure_marks_the_client_offline_and_the_health_check_brings_it_back() {
    let f = fake(|_| Err(anyhow!("connection refused")));
    let checks = Arc::new(AtomicUsize::new(0));
    let client = health_client(&f, checks.clone(), 3);
    let before = rest::get_rpc_stats().errs;
    assert!(client.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.is_err());
    assert!(!client.is_online());
    assert!(rest::get_rpc_stats().errs > before, "the failure is counted in the RPC stats");

    // while offline, calls fail fast with the recorded cause and never reach the transport
    let error = client.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.err().unwrap();
    let ne = error.downcast_ref::<rest::NetworkError>().expect("a NetworkError");
    assert!(ne.unwrap().to_string().contains("connection refused"), "{}", ne.unwrap());
    assert_eq!(f.seen.lock().len(), 1);

    wait_until(|| client.is_online()).await;
    assert!(checks.load(Ordering::SeqCst) >= 3, "reconnected only after the check succeeded");
    assert!(client.last_conn() <= std::time::SystemTime::now());
}

#[tokio::test]
async fn a_precondition_failed_answer_marks_the_client_offline() {
    let f = fake(|_| Ok((412, b"drive id mismatch".to_vec())));
    let checks = Arc::new(AtomicUsize::new(0));
    let client = health_client(&f, checks, usize::MAX);
    let error = client.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.err().unwrap();
    assert_eq!(error.to_string(), "drive id mismatch");
    assert!(!client.is_online());
    client.close();
}

#[tokio::test]
async fn mark_offline_reports_whether_it_started_a_health_check() {
    let f = fake(|_| Ok((200, Vec::new())));
    let checks = Arc::new(AtomicUsize::new(0));
    let test_client = health_client(&f, checks, usize::MAX);
    assert!(test_client.mark_offline(&anyhow!("first")), "online -> offline");
    assert!(!test_client.mark_offline(&anyhow!("second")), "already offline: no second health check");
    let last_error = test_client.last_error().to_string();
    assert!(last_error.ends_with("second"), "{last_error}");
    test_client.close();

    let plain = Arc::new(client(&f, "http://n:1"));
    assert!(!plain.mark_offline(&anyhow!("x")), "no HealthCheckFn: nothing to start");
    assert!(plain.is_online());
}

#[tokio::test]
async fn closing_the_client_stops_the_health_check_loop() {
    let f = fake(|_| Ok((200, Vec::new())));
    let checks = Arc::new(AtomicUsize::new(0));
    let client = health_client(&f, checks.clone(), usize::MAX);
    client.mark_offline(&anyhow!("down"));
    wait_until(|| checks.load(Ordering::SeqCst) >= 2).await;
    client.close();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let settled = checks.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(checks.load(Ordering::SeqCst), settled, "the loop kept probing after Close");
    assert!(!client.is_online());
}

#[test]
fn backoff_stays_between_the_unit_and_the_cap_and_grows_to_the_cap() {
    use rand::SeedableRng;
    let unit = Duration::from_millis(200);
    let cap = Duration::from_secs(30);
    let mut wait = rest::exponential_backoff_wait(rand::rngs::StdRng::seed_from_u64(7), unit, cap);
    for attempt in 0..40 {
        let test_wait = wait(attempt);
        assert!(test_wait >= unit && test_wait <= cap, "attempt {attempt}: {test_wait:?}");
    }
    let mut wait = rest::exponential_backoff_wait(rand::rngs::StdRng::seed_from_u64(7), unit, cap);
    assert!(wait(0) <= unit, "attempt 0 sleeps exactly one unit at most");
}

#[test]
fn backoff_rejects_units_above_one_hour() {
    use rand::SeedableRng;
    let panic_result = s3lite_testkit::catch_panic(|| {
        rest::exponential_backoff_wait(rand::rngs::StdRng::seed_from_u64(1), Duration::from_secs(3601), Duration::from_secs(7200))
    });
    assert_eq!(panic_result.err().as_deref(), Some("unit cannot exceed one hour"));
}

#[test]
fn host_port_helpers() {
    assert!(rest::has_port("host:9000"));
    assert!(!rest::has_port("host"));
    assert!(!rest::has_port("[::1]"));
    assert!(rest::has_port("[::1]:9000"));
    assert_eq!(rest::remove_empty_port("host:"), "host");
    assert_eq!(rest::remove_empty_port("host:9000"), "host:9000");
    assert_eq!(rest::remove_empty_port("[::1]:"), "[::1]");
}

#[test]
fn rest_error_is_a_timeout_with_its_text() {
    let rest_error = rest::RestError("rest: slow".into());
    assert!(rest_error.timeout());
    assert_eq!(rest_error.to_string(), "rest: slow");
}

#[tokio::test]
async fn the_reqwest_adapter_round_trips_through_a_real_server() {
    let router = app(|request| async move {
        let line = format!("{} {} {}", request.method(), request.uri().path(), header_of(&request, "authorization"));
        reply(200, &line)
    });
    let (_srv, address) = serve(router).await;
    let auth: Arc<dyn Fn() -> String + Send + Sync> = Arc::new(|| "t".to_string());
    let tr: Arc<dyn RoundTripper> = Arc::new(reqwest::Client::new());
    let dir = Arc::new(rest::new_client(&url::Url::parse(&format!("http://{address}")).unwrap(), tr, Some(auth)));
    let out = dir.call(&CancellationToken::new(), RestCall::new("v1/echo", &no_values()).with_body(Some(RequestBody::Buffer(bytes::Bytes::from_static(b"b"))), -1)).await.unwrap();
    assert_eq!(read_all(out), "POST /v1/echo Bearer t");
}

#[tokio::test]
async fn the_reqwest_adapter_reports_a_dead_peer_as_a_network_error() {
    let dead = {
        let tcp_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        tcp_listener.local_addr().unwrap()
    };
    let tr: Arc<dyn RoundTripper> = Arc::new(reqwest::Client::new());
    let dir = Arc::new(rest::new_client(&url::Url::parse(&format!("http://{dead}")).unwrap(), tr, None));
    let error = dir.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.err().unwrap();
    assert!(error.downcast_ref::<rest::NetworkError>().is_some(), "{error:#}");
}
