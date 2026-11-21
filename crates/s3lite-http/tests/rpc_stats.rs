//! The process-wide RPC error counter of the REST client. The counter is global, so the tests that assert its exact value
//! live in a binary of their own: no other test of the crate can fail a call while they count.
use anyhow::{anyhow, Result};
use s3lite_http::internal::rest::{self, HttpRequest, HttpResponse, RestCall, RoundTripper};
use s3lite_kernel::internal::ioutil::{IoCloser, IoReadCloser};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::Arc;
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
