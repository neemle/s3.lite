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

/// http.Request
pub struct HttpRequest {
    pub method: String,
    pub url: url::Url,
    pub proto: String,
    pub proto_major: i32,
    pub proto_minor: i32,
    pub header: http::HeaderMap,
    pub body: Option<Box<dyn IoReadCloser + Send>>,
    pub get_body: Option<Arc<dyn Fn() -> Result<Box<dyn IoReadCloser + Send>> + Send + Sync>>,
    pub content_length: i64,
    pub host: String,
    pub ctx: CancellationToken,
    pub deadline: Option<std::time::Instant>,
}

impl HttpRequest {
pub fn context(&self) -> &CancellationToken {
        &self.ctx
    }
}
