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

mod client_close_and_error_accounting;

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
