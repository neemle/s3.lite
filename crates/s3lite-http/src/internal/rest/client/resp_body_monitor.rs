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

pub(crate) struct RespBodyMonitor {
    pub read_closer: Box<dyn IoReadCloser + Send>,
    pub expect_timeouts: bool,
    pub error_status_once: std::sync::Once,
}

impl Read for RespBodyMonitor {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let result = self.read_closer.read(buffer);
        match &result {
            Ok(_) => self.error_status(None),
            Err(error) => {
                let e2: Error = anyhow::Error::from(std::io::Error::new(error.kind(), error.to_string()));
                self.error_status(Some(&e2));
            }
        }
        result
    }
}

impl IoCloser for RespBodyMonitor {
    fn close(&mut self) -> Result<()> {
        let error = self.read_closer.close();
        match &error {
            Ok(_) => self.error_status(None),
            Err(error) => self.error_status(Some(error)),
        }
        error
    }
}

impl RespBodyMonitor {
pub(crate) fn error_status(&self, err: Option<&Error>) {
        if let Some(err) = err
            && xnet::is_network_or_host_down(err, self.expect_timeouts) {
                self.error_status_once.call_once(|| {
                    count_error();
                });
            }
    }
}
