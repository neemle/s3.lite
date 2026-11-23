use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{clean, ctx, wait_for};
use anyhow::Result;
use async_trait::async_trait;
use bytes::Bytes;
use parking_lot::Mutex;
use s3lite_kernel::domain::kernel::roundtrip::{HttpRequest, HttpResponse, ReqBody, RoundTripper};
use s3lite_logsink::internal::logger::target::http;
use s3lite_logsink::internal::logger::LogSink;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// What the scripted transport does with one request.
pub(super) enum Answer {
    Status(u16),
    Fail(&'static str),
    Slow(Duration),
    Hang,
}
