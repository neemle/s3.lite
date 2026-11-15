//! The REST client (internode RPC): request construction, error mapping, offline marking, health-check recovery,
//! and the logging hooks, against a fake `RoundTripper` and (for the transport adapters) a real in-process server.
use crate::common::{reply, serve};
use anyhow::{anyhow, Result};
use s3lite_gostd::vendor::net_http as nh;
use s3lite_http::internal::rest::{self, HttpRequest, HttpResponse, RequestBody, RoundTripper};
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
    async fn RoundTrip(&self, mut req: HttpRequest) -> Result<HttpResponse> {
        let mut body = Vec::new();
        if let Some(b) = req.Body.as_mut() {
            b.read_to_end(&mut body)?;
        }
        let hdr = |k: &str| req.Header.get(k).map(|v| v.to_str().unwrap().to_string());
        let n = {
            let mut seen = self.seen.lock();
            seen.push(Seen {
                method: req.Method.clone(),
                url: req.URL.to_string(),
                auth: hdr("Authorization"),
                stamp: hdr("X-Minio-Time"),
                body,
                content_length: req.ContentLength,
            });
            seen.len()
        };
        let (code, data) = (self.answer)(n)?;
        Ok(HttpResponse {
            Status: format!("{code} status"),
            StatusCode: code,
            Header: http::HeaderMap::new(),
            Body: Box::new(rest::NopCloser(Cursor::new(data))),
        })
    }
}

fn fake(answer: impl Fn(usize) -> Result<(u16, Vec<u8>)> + Send + Sync + 'static) -> Arc<Fake> {
    Arc::new(Fake { seen: Default::default(), answer: Box::new(answer) })
}

fn client(f: &Arc<Fake>, base: &str) -> rest::Client {
    rest::NewClient(&url::Url::parse(base).unwrap(), f.clone(), None)
}

fn no_values() -> HashMap<String, Vec<String>> {
    HashMap::new()
}

fn read_all(mut r: Box<dyn s3lite_kernel::internal::ioutil::IoReadCloser + Send>) -> String {
    let mut s = String::new();
    r.read_to_string(&mut s).unwrap();
    s
}

#[tokio::test]
async fn call_posts_to_the_joined_path_with_the_sorted_query() {
    let f = fake(|_| Ok((200, b"pong".to_vec())));
    let c = Arc::new(client(&f, "http://node1:9000/base/"));
    let mut v = no_values();
    v.insert("b".into(), vec!["x y".into()]);
    v.insert("a".into(), vec!["1".into(), "2".into()]);
    let out = c.Call(&CancellationToken::new(), "v1/ping", &v, None, -1).await.unwrap();
    assert_eq!(read_all(out), "pong");
    let seen = f.seen.lock()[0].clone();
    assert_eq!(seen.method, "POST");
    assert_eq!(seen.url, "http://node1:9000/base/v1/ping?a=1&a=2&b=x+y");
}

#[tokio::test]
async fn call_with_http_method_uses_the_given_verb_and_sends_the_body() {
    let f = fake(|_| Ok((200, Vec::new())));
    let c = Arc::new(client(&f, "http://node1:9000"));
    let body = RequestBody::Buffer(bytes::Bytes::from_static(b"payload"));
    c.CallWithHTTPMethod(&CancellationToken::new(), "PUT", "/obj", &no_values(), Some(body), -1).await.unwrap();
    let seen = f.seen.lock()[0].clone();
    assert_eq!((seen.method.as_str(), seen.url.as_str()), ("PUT", "http://node1:9000/obj"));
    assert_eq!(seen.body, b"payload");
    assert_eq!(seen.content_length, 7);
}

#[tokio::test]
async fn an_explicit_length_overrides_the_buffer_length_for_streams() {
    let f = fake(|_| Ok((200, Vec::new())));
    let c = Arc::new(client(&f, "http://node1:9000"));
    let stream = RequestBody::Reader(Box::new(rest::NopCloser(Cursor::new(b"0123456789".to_vec()))));
    c.Call(&CancellationToken::new(), "/up", &no_values(), Some(stream), 10).await.unwrap();
    let seen = f.seen.lock()[0].clone();
    assert_eq!(seen.content_length, 10);
    assert_eq!(seen.body, b"0123456789");
}

#[tokio::test]
async fn requests_carry_a_bearer_token_from_the_auth_callback_and_a_nanosecond_timestamp() {
    let f = fake(|_| Ok((200, Vec::new())));
    let auth: Arc<dyn Fn() -> String + Send + Sync> = Arc::new(|| "tok-123".to_string());
    let c = Arc::new(rest::NewClient(&url::Url::parse("http://n:1").unwrap(), f.clone(), Some(auth)));
    c.Call(&CancellationToken::new(), "x", &no_values(), None, -1).await.unwrap();
    let seen = f.seen.lock()[0].clone();
    assert_eq!(seen.auth.as_deref(), Some("Bearer tok-123"));
    let ns: i64 = seen.stamp.unwrap().parse().unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as i64;
    assert!((now - ns).abs() < 60_000_000_000, "X-Minio-Time is not the current time in ns: {ns} vs {now}");
}

#[tokio::test]
async fn no_auth_callback_means_no_authorization_header() {
    let f = fake(|_| Ok((200, Vec::new())));
    let c = Arc::new(client(&f, "http://n:1"));
    c.Call(&CancellationToken::new(), "x", &no_values(), None, -1).await.unwrap();
    assert_eq!(f.seen.lock()[0].auth, None);
}

#[tokio::test]
async fn a_non_200_answer_becomes_an_error_carrying_the_body() {
    let f = fake(|_| Ok((403, b"access denied".to_vec())));
    let c = Arc::new(client(&f, "http://n:1"));
    let e = c.Call(&CancellationToken::new(), "x", &no_values(), None, -1).await.err().unwrap();
    assert_eq!(e.to_string(), "access denied");
    assert!(c.IsOnline(), "an application error does not take the peer offline");
}

#[tokio::test]
async fn a_non_200_answer_without_a_body_reports_the_status_line() {
    let f = fake(|_| Ok((500, Vec::new())));
    let c = Arc::new(client(&f, "http://n:1"));
    let e = c.Call(&CancellationToken::new(), "x", &no_values(), None, -1).await.err().unwrap();
    assert_eq!(e.to_string(), "500 status");
}

#[tokio::test]
async fn an_error_body_is_cut_at_max_err_response_size() {
    let f = fake(|_| Ok((400, b"0123456789".to_vec())));
    let mut c = client(&f, "http://n:1");
    c.MaxErrResponseSize = 4;
    let e = Arc::new(c).Call(&CancellationToken::new(), "x", &no_values(), None, -1).await.err().unwrap();
    assert_eq!(e.to_string(), "0123");
}

#[tokio::test]
async fn a_closed_client_refuses_calls_without_touching_the_transport() {
    let f = fake(|_| Ok((200, Vec::new())));
    let c = Arc::new(client(&f, "http://n:1"));
    c.Close();
    assert!(!c.IsOnline());
    let e = c.Call(&CancellationToken::new(), "x", &no_values(), None, -1).await.err().unwrap();
    let ne = e.downcast_ref::<rest::NetworkError>().expect("a NetworkError");
    assert_eq!(ne.Error(), rest::ErrClientClosed);
    assert!(f.seen.lock().is_empty());
}

#[tokio::test]
async fn a_transport_error_is_a_network_error_and_without_health_check_the_client_stays_online() {
    let f = fake(|_| Err(anyhow!("connection refused")));
    let c = Arc::new(client(&f, "http://n:1"));
    let e = c.Call(&CancellationToken::new(), "x", &no_values(), None, -1).await.err().unwrap();
    let ne = e.downcast_ref::<rest::NetworkError>().expect("a NetworkError");
    assert!(ne.Unwrap().to_string().contains("connection refused"));
    assert!(c.IsOnline(), "without HealthCheckFn there is no offline state");
}

fn health_client(f: &Arc<Fake>, checks: Arc<AtomicUsize>, succeed_from: usize) -> Arc<rest::Client> {
    let mut c = client(f, "http://deadnode:9000");
    c.HealthCheckFn = Some(Arc::new(move || {
        let n = checks.fetch_add(1, Ordering::SeqCst) + 1;
        Box::pin(async move { n >= succeed_from })
    }));
    Arc::new(c)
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
    let c = health_client(&f, checks.clone(), 3);
    let before = rest::GetRPCStats().Errs;
    assert!(c.Call(&CancellationToken::new(), "x", &no_values(), None, -1).await.is_err());
    assert!(!c.IsOnline());
    assert!(rest::GetRPCStats().Errs > before, "the failure is counted in the RPC stats");

    // while offline, calls fail fast with the recorded cause and never reach the transport
    let e = c.Call(&CancellationToken::new(), "x", &no_values(), None, -1).await.err().unwrap();
    let ne = e.downcast_ref::<rest::NetworkError>().expect("a NetworkError");
    assert!(ne.Unwrap().to_string().contains("connection refused"), "{}", ne.Unwrap());
    assert_eq!(f.seen.lock().len(), 1);

    wait_until(|| c.IsOnline()).await;
    assert!(checks.load(Ordering::SeqCst) >= 3, "reconnected only after the check succeeded");
    assert!(c.LastConn() <= std::time::SystemTime::now());
}

#[tokio::test]
async fn a_precondition_failed_answer_marks_the_client_offline() {
    let f = fake(|_| Ok((412, b"drive id mismatch".to_vec())));
    let checks = Arc::new(AtomicUsize::new(0));
    let c = health_client(&f, checks, usize::MAX);
    let e = c.Call(&CancellationToken::new(), "x", &no_values(), None, -1).await.err().unwrap();
    assert_eq!(e.to_string(), "drive id mismatch");
    assert!(!c.IsOnline());
    c.Close();
}

#[tokio::test]
async fn mark_offline_reports_whether_it_started_a_health_check() {
    let f = fake(|_| Ok((200, Vec::new())));
    let checks = Arc::new(AtomicUsize::new(0));
    let c = health_client(&f, checks, usize::MAX);
    assert!(c.MarkOffline(&anyhow!("first")), "online -> offline");
    assert!(!c.MarkOffline(&anyhow!("second")), "already offline: no second health check");
    let e = c.LastError().to_string();
    assert!(e.ends_with("second"), "{e}");
    c.Close();

    let plain = Arc::new(client(&f, "http://n:1"));
    assert!(!plain.MarkOffline(&anyhow!("x")), "no HealthCheckFn: nothing to start");
    assert!(plain.IsOnline());
}

#[tokio::test]
async fn closing_the_client_stops_the_health_check_loop() {
    let f = fake(|_| Ok((200, Vec::new())));
    let checks = Arc::new(AtomicUsize::new(0));
    let c = health_client(&f, checks.clone(), usize::MAX);
    c.MarkOffline(&anyhow!("down"));
    wait_until(|| checks.load(Ordering::SeqCst) >= 2).await;
    c.Close();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let settled = checks.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(checks.load(Ordering::SeqCst), settled, "the loop kept probing after Close");
    assert!(!c.IsOnline());
}

#[test]
fn backoff_stays_between_the_unit_and_the_cap_and_grows_to_the_cap() {
    use rand::SeedableRng;
    let unit = Duration::from_millis(200);
    let cap = Duration::from_secs(30);
    let mut wait = rest::exponentialBackoffWait(rand::rngs::StdRng::seed_from_u64(7), unit, cap);
    for attempt in 0..40 {
        let d = wait(attempt);
        assert!(d >= unit && d <= cap, "attempt {attempt}: {d:?}");
    }
    let mut wait = rest::exponentialBackoffWait(rand::rngs::StdRng::seed_from_u64(7), unit, cap);
    assert!(wait(0) <= unit, "attempt 0 sleeps exactly one unit at most");
}

#[test]
fn backoff_rejects_units_above_one_hour() {
    use rand::SeedableRng;
    let r = s3lite_testkit::catch_panic(|| {
        rest::exponentialBackoffWait(rand::rngs::StdRng::seed_from_u64(1), Duration::from_secs(3601), Duration::from_secs(7200))
    });
    assert_eq!(r.err().as_deref(), Some("unit cannot exceed one hour"));
}

#[test]
fn host_port_helpers() {
    assert!(rest::hasPort("host:9000"));
    assert!(!rest::hasPort("host"));
    assert!(!rest::hasPort("[::1]"));
    assert!(rest::hasPort("[::1]:9000"));
    assert_eq!(rest::removeEmptyPort("host:"), "host");
    assert_eq!(rest::removeEmptyPort("host:9000"), "host:9000");
    assert_eq!(rest::removeEmptyPort("[::1]:"), "[::1]");
}

#[test]
fn rest_error_is_a_timeout_with_its_text() {
    let e = rest::restError("rest: slow".into());
    assert!(e.Timeout());
    assert_eq!(e.to_string(), "rest: slow");
}

#[tokio::test]
async fn the_reqwest_adapter_round_trips_through_a_real_server() {
    let h = nh::HandlerFunc::new(|mut w: nh::ResponseWriterHandle, r: nh::Request| async move {
        let line = format!("{} {} {}", r.Method, r.URL.Path, r.Header.Get("Authorization"));
        reply(&mut w, 200, &line);
    });
    let (_srv, addr) = serve(h).await;
    let auth: Arc<dyn Fn() -> String + Send + Sync> = Arc::new(|| "t".to_string());
    let tr: Arc<dyn RoundTripper> = Arc::new(reqwest::Client::new());
    let c = Arc::new(rest::NewClient(&url::Url::parse(&format!("http://{addr}")).unwrap(), tr, Some(auth)));
    let out = c.Call(&CancellationToken::new(), "v1/echo", &no_values(), Some(RequestBody::Buffer(bytes::Bytes::from_static(b"b"))), -1).await.unwrap();
    assert_eq!(read_all(out), "POST /v1/echo Bearer t");
}

#[tokio::test]
async fn the_reqwest_adapter_reports_a_dead_peer_as_a_network_error() {
    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let tr: Arc<dyn RoundTripper> = Arc::new(reqwest::Client::new());
    let c = Arc::new(rest::NewClient(&url::Url::parse(&format!("http://{dead}")).unwrap(), tr, None));
    let e = c.Call(&CancellationToken::new(), "x", &no_values(), None, -1).await.err().unwrap();
    assert!(e.downcast_ref::<rest::NetworkError>().is_some(), "{e:#}");
}
