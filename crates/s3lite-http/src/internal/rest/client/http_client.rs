use crate::internal::http as xhttp;
use crate::pkg::net as xnet;
use bytes::Bytes;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use std::io::Read;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use tokio_util::sync::CancellationToken;
use crate::internal::ioutil::{IoCloser, IoReadCloser};
use s3lite_ctx::Ctx;
use crate::internal::rest::log_hook::{rest_log_event, rest_log_once_if};
use crate::internal::rest::rpc_stats::count_error;
use anyhow::anyhow;
use rand::{RngExt, SeedableRng};
use crate::internal::rest::client::http_request::HttpRequest;
use crate::internal::rest::client::http_response::HttpResponse;
use crate::internal::rest::client::round_tripper::RoundTripper;

/// http.Client
pub(crate) struct HttpClient {
    pub transport: Arc<dyn RoundTripper>,
}

impl HttpClient {
pub async fn execute(&self, request: HttpRequest) -> Result<HttpResponse> {
        self.transport.round_trip(request).await
    }
}
