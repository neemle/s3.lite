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

// ---- stand-ins for Go net/http types used by this package ----

/// NopCloser - io.NopCloser
pub struct NopCloser<R>(pub R);

impl<R: Read> Read for NopCloser<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buffer)
    }
}

impl<R> IoCloser for NopCloser<R> {
    fn close(&mut self) -> Result<()> {
        Ok(())
    }
}
