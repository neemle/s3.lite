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

/// NetworkError - error type in case of errors related to http/transport
/// for ex. connection refused, connection reset, dns resolution failure etc.
/// All errors returned by storage-rest-server (ex StorageError::FileNotFound, StorageError::DiskNotFound) are not considered to be network errors.
#[derive(Debug)]
pub struct NetworkError {
    pub err: Error,
}

impl NetworkError {
pub fn error(&self) -> String {
        self.err.to_string()
    }

/// Unwrap returns the error wrapped in NetworkError.
    pub fn unwrap(&self) -> &Error {
        &self.err
    }
}

impl std::fmt::Display for NetworkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.err)
    }
}

impl std::error::Error for NetworkError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.err.as_ref())
    }
}
