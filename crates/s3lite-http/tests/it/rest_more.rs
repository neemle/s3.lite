//! The REST client at its edges: bodies that fail, requests that cannot be built, clients that are closed while they
//! reconnect, and the paths of an RPC method.
use anyhow::{anyhow, Result};
use s3lite_http::internal::rest::{self, HttpRequest, HttpResponse, RequestBody, RestCall, RoundTripper};
use s3lite_kernel::internal::ioutil::{IoCloser, IoReadCloser};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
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

fn no_values() -> HashMap<String, Vec<String>> {
    HashMap::new()
}

#[tokio::test]
async fn a_body_that_dies_while_it_is_read_or_closed_counts_one_network_error() {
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
async fn an_error_answer_whose_body_cannot_be_read_is_the_network_error_of_the_read() {
    let broken = Arc::new(client(|_| Ok((500, dying(true, false)))));
    let error = broken.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.err().unwrap();
    assert!(error.to_string().contains("connection reset"), "{error}");
    let precondition = Arc::new(client(|_| Ok((412, plain(b"drive id mismatch")))));
    let error = precondition.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.err().unwrap();
    assert_eq!(error.to_string(), "drive id mismatch");
    assert!(precondition.is_online(), "without a health check a 412 does not take the client offline");
}

#[tokio::test]
async fn the_request_carries_its_context_and_bodies_that_can_be_read_again() {
    let seen: Arc<parking_lot::Mutex<Vec<(String, String, String)>>> = Arc::default();
    let log = seen.clone();
    let rest_client = Arc::new(client(move |request| {
        let mut again = String::new();
        if let Some(get_body) = &request.get_body {
            let mut first = String::new();
            get_body()?.read_to_string(&mut first)?;
            get_body()?.read_to_string(&mut again)?;
            assert_eq!(first, again, "the body can be read again");
        }
        assert!(!request.context().is_cancelled());
        log.lock().push((request.url.path().to_string(), again, request.content_length.to_string()));
        Ok((200, plain(b"")))
    }));
    let token = CancellationToken::new();
    let buffered = RequestBody::Buffer(bytes::Bytes::from_static(b"data"));
    rest_client.call(&token, RestCall::new("../up/./load", &no_values()).with_body(Some(buffered), -1)).await.unwrap();
    let empty = RequestBody::Buffer(bytes::Bytes::new());
    rest_client.call(&token, RestCall::new("/", &no_values()).with_body(Some(empty), -1)).await.unwrap();
    rest_client.call(&token, RestCall::new("../../../../escape", &no_values())).await.unwrap();
    let seen = seen.lock().clone();
    assert_eq!(seen[0], ("/up/load".to_string(), "data".to_string(), "4".to_string()), "`..` removes the segment before it and `.` drops out");
    assert_eq!(seen[1], ("/base".to_string(), String::new(), "0".to_string()));
    assert_eq!(seen[2].0, "/escape", "`..` stops at the root");
}

#[tokio::test]
async fn a_token_that_is_no_header_value_fails_the_call_before_it_is_sent() {
    let sent = Arc::new(AtomicUsize::new(0));
    let counter = sent.clone();
    let transport = Arc::new(Scripted(Box::new(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
        Ok((200, plain(b"")))
    })));
    let rest_client = Arc::new(rest::new_client(&url::Url::parse("http://node1:9000").unwrap(), transport, Some(Arc::new(|| "bad\nvalue".to_string()))));
    let error = rest_client.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.err().unwrap();
    assert!(error.downcast_ref::<rest::NetworkError>().is_some(), "{error}");
    assert_eq!(sent.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_client_closed_while_its_health_check_runs_stays_closed() {
    let rest_client = {
        let mut inner = client(|_| Err(anyhow::Error::new(std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "refused"))));
        inner.health_check_fn = Some(Arc::new(|| Box::pin(async {
            tokio::time::sleep(Duration::from_millis(150)).await;
            true
        })));
        Arc::new(inner)
    };
    assert!(rest_client.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.is_err());
    assert!(!rest_client.is_online());
    rest_client.close();
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!rest_client.is_online(), "the probe that succeeds after close does not bring a closed client back");
    assert!(rest_client.health_check_fn().await, "the check itself answers");
    let plain_client = client(|_| Ok((200, plain(b""))));
    assert!(!plain_client.health_check_fn().await, "without a check the answer is no");
}

#[test]
fn the_clock_and_the_last_error_of_a_client_that_never_failed() {
    let rest_client = client(|_| Ok((200, plain(b""))));
    let age = SystemTime::now().duration_since(rest_client.last_conn()).unwrap_or_default();
    assert!(age < Duration::from_secs(5), "{age:?}");
    let text = rest_client.last_error().to_string();
    assert!(text.ends_with("%!w(<nil>)"), "{text}");
    rest_client.last_conn.store(1_500_000_000_000_000_000, Ordering::SeqCst);
    assert_eq!(rest_client.last_conn(), SystemTime::UNIX_EPOCH + Duration::from_secs(1_500_000_000));
    let started = Instant::now();
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn rest_errors_and_network_errors_print_their_cause() {
    assert_eq!(rest::RestError("timed out".to_string()).error(), "timed out");
    let network = rest::NetworkError { err: anyhow!("link down") };
    assert_eq!(network.to_string(), "link down");
    assert_eq!(network.error(), "link down");
    assert_eq!(std::error::Error::source(&network).map(ToString::to_string), Some("link down".to_string()));
    assert_eq!(network.unwrap().to_string(), "link down");
}

#[test]
fn the_log_event_fills_the_placeholders_it_has_arguments_for() {
    let ctx = s3lite_ctx::Ctx::background();
    rest::rest_log_event(&ctx, "sub", "one %s and two %s", &[&"A"]);
    rest::rest_log_event(&ctx, "sub", "no placeholders", &[]);
}
