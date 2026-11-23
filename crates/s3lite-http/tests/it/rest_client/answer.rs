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

pub(super) type Answer = Box<dyn Fn(usize) -> Result<(u16, Vec<u8>)> + Send + Sync>;
