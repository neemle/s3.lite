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
use crate::internal::rest::client::request_body::RequestBody;

/// One REST call: the remote method with its query values and, optionally, a body (`length` is its size, -1 when unknown).
pub struct RestCall<'a> {
    pub(super) rpc_method: &'a str,
    pub(super) values: &'a HashMap<String, Vec<String>>,
    pub(super) body: Option<RequestBody>,
    pub(super) length: i64,
}

impl<'a> RestCall<'a> {
/// A call of `rpc_method` with the query `values`, without a body.
    pub fn new(rpc_method: &'a str, values: &'a HashMap<String, Vec<String>>) -> RestCall<'a> {
        RestCall { rpc_method, values, body: None, length: -1 }
    }

/// The call carries `body` of `length` bytes (-1 when the length is unknown).
    pub fn with_body(mut self, body: Option<RequestBody>, length: i64) -> RestCall<'a> {
        self.body = body;
        self.length = length;
        self
    }
}
