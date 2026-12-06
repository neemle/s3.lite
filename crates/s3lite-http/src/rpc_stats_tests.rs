//! REST client tests using the round-tripper seam. Tests that inspect the process-wide RPC counter share `COUNTING`.
use anyhow::{anyhow, Result};
use crate::internal::rest::{self, HttpRequest, HttpResponse, RestCall, RoundTripper};
use s3lite_kernel::internal::ioutil::{IoCloser, IoReadCloser};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

/// A response body that fails like a dead network, on read or on close.
struct Dying {
    data: Cursor<Vec<u8>>,
    fail_read: bool,
    fail_close: bool,
}

impl Read for Dying {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.fail_read {
            return Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "connection reset by peer"));
        }
        self.data.read(buffer)
    }
}

impl IoCloser for Dying {
    fn close(&mut self) -> Result<()> {
        if self.fail_close {
            return Err(anyhow::Error::new(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "connection reset by peer")));
        }
        Ok(())
    }
}

type Answer = Box<dyn Fn(&HttpRequest) -> Result<(u16, Box<dyn IoReadCloser + Send>)> + Send + Sync>;

struct Scripted(Answer);

#[async_trait::async_trait]
impl RoundTripper for Scripted {
    async fn round_trip(&self, request: HttpRequest) -> Result<HttpResponse> {
        let (status_code, body) = (self.0)(&request)?;
        Ok(HttpResponse { status: format!("{status_code} status"), status_code, header: http::HeaderMap::new(), body })
    }
}

fn plain(data: &[u8]) -> Box<dyn IoReadCloser + Send> {
    Box::new(rest::NopCloser(Cursor::new(data.to_vec())))
}

fn dying(fail_read: bool, fail_close: bool) -> Box<dyn IoReadCloser + Send> {
    Box::new(Dying { data: Cursor::new(b"partial".to_vec()), fail_read, fail_close })
}

fn client(answer: impl Fn(&HttpRequest) -> Result<(u16, Box<dyn IoReadCloser + Send>)> + Send + Sync + 'static) -> rest::Client {
    rest::new_client(&url::Url::parse("http://node1:9000/base").unwrap(), Arc::new(Scripted(Box::new(answer))), None)
}

/// The two tests count the same global: one at a time.
static COUNTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn no_values() -> HashMap<String, Vec<String>> {
    HashMap::new()
}

#[tokio::test]
async fn a_body_that_dies_while_it_is_read_or_closed_counts_one_network_error() {
    let _one_at_a_time = COUNTING.lock().await;
    let before = rest::get_rpc_stats().errs;
    let reading = Arc::new(client(|_| Ok((200, dying(true, false)))));
    let mut body = reading.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.unwrap();
    let mut sink = Vec::new();
    assert!(body.read_to_end(&mut sink).is_err());
    assert!(body.read_to_end(&mut sink).is_err(), "only the first failure of a body is counted");
    assert_eq!(rest::get_rpc_stats().errs, before + 1);

    let closing = Arc::new(client(|_| Ok((200, dying(false, true)))));
    let mut body = closing.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.unwrap();
    let mut text = String::new();
    body.read_to_string(&mut text).unwrap();
    assert_eq!(text, "partial");
    assert!(body.close().is_err());
    assert_eq!(rest::get_rpc_stats().errs, before + 2);

    let healthy = Arc::new(client(|_| Ok((200, plain(b"fine")))));
    let mut body = healthy.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.unwrap();
    let mut text = String::new();
    body.read_to_string(&mut text).unwrap();
    body.close().unwrap();
    assert_eq!(rest::get_rpc_stats().errs, before + 2, "a body that ends well counts nothing");
}

#[tokio::test]
async fn a_client_without_metrics_leaves_the_counters_alone_and_a_plain_error_is_no_outage() {
    let _one_at_a_time = COUNTING.lock().await;
    let before = rest::get_rpc_stats().errs;
    let mut quiet = client(|_| Err(anyhow::Error::new(std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "refused"))));
    quiet.no_metrics = true;
    let quiet = Arc::new(quiet);
    assert!(quiet.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.is_err());
    assert_eq!(rest::get_rpc_stats().errs, before, "no_metrics keeps the failure out of the counters");

    let odd = Arc::new(client(|_| Err(anyhow!("the transport said something odd"))));
    let error = odd.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.err().unwrap();
    assert!(error.downcast_ref::<rest::NetworkError>().is_some());
    assert!(odd.is_online(), "an error that is not a network failure leaves the client online");
}

#[tokio::test]
async fn rpc_calls_send_sorted_query_authentication_and_replayable_body() {
    let mut rpc = client(|request| {
        assert_eq!(request.method, "PUT");
        assert_eq!(request.url.path(), "/base/buckets/read");
        assert_eq!(request.url.query(), Some("key=part+one&key=part%2Ftwo&version=7"));
        assert_eq!(request.host, "node1:9000");
        assert_eq!(request.header["authorization"], "Bearer test-credential");
        assert!(request.header["x-s3lite-time"].to_str().unwrap().parse::<u64>().unwrap() > 0);
        assert_eq!(request.content_length, 7);
        assert!(!request.context().is_cancelled());
        let mut replay = request.get_body.as_ref().unwrap()()?;
        let mut content = String::new();
        replay.read_to_string(&mut content)?;
        assert_eq!(content, "payload");
        Ok((200, plain(b"accepted")))
    });
    rpc.auth = Some(Arc::new(|| "test-credential".into()));
    let rpc = Arc::new(rpc);
    let query = HashMap::from([
        ("version".into(), vec!["7".into()]),
        ("key".into(), vec!["part one".into(), "part/two".into()]),
    ]);
    let body = rest::RequestBody::Buffer(bytes::Bytes::from_static(b"payload"));
    let call = RestCall::new("/buckets/./cache/../read", &query).with_body(Some(body), 7);
    let mut reply = rpc.call_with_http_method(&CancellationToken::new(), "PUT", call).await.unwrap();
    let mut received = String::new();
    reply.read_to_string(&mut received).unwrap();
    assert_eq!(received, "accepted");
}

#[test]
fn request_bodies_keep_empty_and_single_pass_readers_distinct() {
    let rpc = client(|_| panic!("only request creation is under test"));
    let ctx = CancellationToken::new();
    let url = url::Url::parse("https://node1.example/probe").unwrap();
    let empty = rest::RequestBody::BytesReader(bytes::Bytes::new());
    let request = rpc.new_request(&ctx, "POST", url.clone(), Some(empty)).unwrap();
    assert_eq!(request.host, "node1.example");
    assert_eq!(request.content_length, 0);
    assert_eq!(request.get_body.unwrap()().unwrap().read(&mut [0; 1]).unwrap(), 0);

    let streaming = rest::RequestBody::Reader(plain(b"streamed"));
    let request = rpc.new_request(&ctx, "POST", url, Some(streaming)).unwrap();
    assert!(request.get_body.is_none());
    let mut data = String::new();
    request.body.unwrap().read_to_string(&mut data).unwrap();
    assert_eq!(data, "streamed");
}

#[tokio::test]
async fn invalid_authorization_fails_before_the_transport_is_called() {
    let mut rpc = client(|_| panic!("transport called with invalid header"));
    rpc.auth = Some(Arc::new(|| "line one\nline two".into()));
    let error =
        Arc::new(rpc).call(&CancellationToken::new(), RestCall::new("inspect", &no_values())).await.err().unwrap();
    let error = error.downcast_ref::<rest::NetworkError>().unwrap();
    assert!(error.unwrap().downcast_ref::<http::header::InvalidHeaderValue>().is_some());
    assert_eq!(error.error(), error.to_string());
    assert!(std::error::Error::source(error).is_some());
}

#[tokio::test]
async fn error_responses_report_a_bounded_message_or_fall_back_to_status() {
    let mut rpc = client(|_| Ok((403, plain(b"denied by policy"))));
    rpc.max_err_response_size = 6;
    let error = Arc::new(rpc).call(&CancellationToken::new(), RestCall::new("stat", &no_values())).await.err().unwrap();
    assert_eq!(error.to_string(), "denied");
    assert!(error.downcast_ref::<rest::NetworkError>().is_none());

    let rpc = Arc::new(client(|_| Ok((404, plain(b"")))));
    let error = rpc.call(&CancellationToken::new(), RestCall::new("stat", &no_values())).await.err().unwrap();
    assert_eq!(error.to_string(), "404 status");
    assert!(rpc.is_online());
}

#[tokio::test]
async fn a_failed_error_body_read_returns_the_original_io_error() {
    let _one_at_a_time = COUNTING.lock().await;
    let before = rest::get_rpc_stats().errs;
    let rpc = Arc::new(client(|_| Ok((500, dying(true, false)))));
    let error = rpc.call(&CancellationToken::new(), RestCall::new("stat", &no_values())).await.err().unwrap();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::ConnectionReset);
    assert_eq!(rest::get_rpc_stats().errs, before + 1);
    assert!(rpc.is_online());
}

#[tokio::test]
async fn closing_a_client_stops_calls_before_the_transport() {
    let rpc = Arc::new(client(|_| panic!("closed transport was called")));
    assert!(!rpc.health_check_fn().await);
    rpc.close();
    assert!(!rpc.is_online());
    let error = rpc.call(&CancellationToken::new(), RestCall::new("stat", &no_values())).await.err().unwrap();
    assert_eq!(error.downcast_ref::<rest::NetworkError>().unwrap().error(), rest::ERR_CLIENT_CLOSED);
}

#[tokio::test]
async fn reconnect_retries_a_failed_probe_and_fails_calls_fast_while_offline() {
    let probes = Arc::new(AtomicUsize::new(0));
    let successful = Arc::new(Notify::new());
    let mut rpc = client(|_| panic!("offline transport was called"));
    let (count, success) = (probes.clone(), successful.clone());
    rpc.health_check_fn = Some(Arc::new(move || {
        let (count, success) = (count.clone(), success.clone());
        Box::pin(async move {
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                return false;
            }
            success.notify_one();
            true
        })
    }));
    let rpc = Arc::new(rpc);
    assert!(rpc.mark_offline(&anyhow!("maintenance")));
    assert!(!rpc.mark_offline(&anyhow!("maintenance")), "an offline client has only one probe task");
    let error = rpc.call(&CancellationToken::new(), RestCall::new("stat", &no_values())).await.err().unwrap();
    assert!(error.to_string().contains("maintenance"));
    assert!(!rpc.is_online());
    tokio::time::timeout(Duration::from_secs(3), successful.notified()).await.unwrap();
    assert!(rpc.is_online());
    assert_eq!(probes.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn drive_precondition_failures_trigger_reconnect_with_a_health_probe() {
    let pending = Arc::new(Notify::new());
    let started = Arc::new(Notify::new());
    let finished = Arc::new(Notify::new());
    let mut rpc = client(|_| Ok((412, plain(b"drive member changed"))));
    rpc.no_metrics = true;
    let wait = pending.clone();
    let running = started.clone();
    let completed = finished.clone();
    rpc.health_check_fn = Some(Arc::new(move || {
        let (wait, running, completed) = (wait.clone(), running.clone(), completed.clone());
        Box::pin(async move {
            running.notify_one();
            wait.notified().await;
            completed.notify_one();
            true
        })
    }));
    let rpc = Arc::new(rpc);
    let error = rpc.call(&CancellationToken::new(), RestCall::new("stat", &no_values())).await.err().unwrap();
    assert_eq!(error.to_string(), "drive member changed");
    assert!(!rpc.is_online());
    tokio::time::timeout(Duration::from_secs(2), started.notified()).await.unwrap();
    rpc.close();
    pending.notify_one();
    tokio::time::timeout(Duration::from_secs(2), finished.notified()).await.unwrap();
    assert!(!rpc.is_online());
}

#[tokio::test]
async fn a_network_outage_starts_a_probe_even_when_the_client_disables_metrics() {
    let mut rpc = client(|_| Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into()));
    rpc.no_metrics = true;
    rpc.health_check_fn = Some(Arc::new(|| Box::pin(std::future::pending())));
    let rpc = Arc::new(rpc);
    let error = rpc.call(&CancellationToken::new(), RestCall::new("read", &no_values())).await.err().unwrap();
    assert!(error.is::<rest::NetworkError>());
    assert!(!rpc.is_online());
    assert!(rpc.last_error().to_string().contains("connection refused"));
    rpc.close();
}

#[tokio::test]
async fn an_application_error_is_not_an_outage_and_unmonitored_replies_can_be_read() {
    let mut rpc = client(|request| {
        if request.url.path().ends_with("/update") {
            return Ok((403, plain(b"denied")));
        }
        Ok((200, plain(b"ready")))
    });
    rpc.no_metrics = true;
    rpc.health_check_fn = Some(Arc::new(|| Box::pin(async { true })));
    let rpc = Arc::new(rpc);
    assert!(rpc.last_error().to_string().ends_with("%!w(<nil>)"));
    assert!(rpc.health_check_fn().await);
    let ctx = CancellationToken::new();
    let denied = rpc.call(&ctx, RestCall::new("update", &no_values())).await.err().unwrap();
    assert_eq!(denied.to_string(), "denied");
    assert!(rpc.is_online());
    let mut reply = rpc.call(&ctx, RestCall::new("status", &no_values())).await.unwrap();
    let mut body = String::new();
    reply.read_to_string(&mut body).unwrap();
    assert_eq!(body, "ready");
}

#[test]
fn backoff_stays_bounded_for_many_retries() {
    use rand::SeedableRng;

    let unit = Duration::from_millis(200);
    let ceiling = Duration::from_secs(30);
    let mut wait = rest::exponential_backoff_wait(rand::rngs::StdRng::seed_from_u64(7), unit, ceiling);
    assert!((unit..=ceiling).contains(&wait(17)));
}

#[test]
#[should_panic(expected = "unit cannot exceed one hour")]
fn a_backoff_unit_over_an_hour_is_rejected_before_it_can_overflow() {
    use rand::SeedableRng;

    let unit = Duration::from_secs(3601);
    let _ = rest::exponential_backoff_wait(rand::rngs::StdRng::seed_from_u64(7), unit, Duration::from_secs(7200));
}

#[tokio::test]
async fn closing_a_client_before_its_scheduled_reconnect_prevents_the_probe() {
    let mut rpc = client(|_| panic!("closed client cannot send requests"));
    let calls = Arc::new(AtomicUsize::new(0));
    let probes = calls.clone();
    rpc.health_check_fn = Some(Arc::new(move || {
        probes.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { true })
    }));
    let rpc = Arc::new(rpc);
    assert!(rpc.mark_offline(&anyhow!("network down")));
    // On the current-thread runtime, this closes the client before the spawned future is first polled.
    rpc.close();
    tokio::time::timeout(Duration::from_secs(2), async {
        while Arc::strong_count(&rpc) > 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert!(!rpc.is_online());
}
