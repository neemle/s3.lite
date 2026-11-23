use crate::common::{app, header_of, reply, serve};
use anyhow::{Result, anyhow};
use s3lite_http::internal::rest;
use s3lite_http::internal::rest::{HttpRequest, HttpResponse, RequestBody, RestCall, RoundTripper};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// What the fake transport saw of one request.
#[derive(Debug, Clone)]
pub(super) struct Seen {
    pub(super) method: String,
    pub(super) url: String,
    pub(super) auth: Option<String>,
    pub(super) stamp: Option<String>,
    pub(super) body: Vec<u8>,
    pub(super) content_length: i64,
}
