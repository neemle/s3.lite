//! PORT OF go-src/internal/bucket/bandwidth/reader.go (107 lines)
#![warn(unused_must_use)]
use crate::internal::bucket::bandwidth::monitor::{BucketThrottle, Monitor, rate};
#[cfg(test)]
use crate::internal::bucket::bandwidth::monitor::new_monitor;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;
use futures::future::BoxFuture;
use std::pin::Pin;
use std::task::{ready, Context, Poll};
use tokio::io::{AsyncRead, ReadBuf};
use tokio_util::sync::CancellationToken;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// MonitoredReader represents a throttled reader subject to bandwidth monitoring
pub struct MonitoredReader {
    pub inner: Box<dyn AsyncRead + Send + Unpin>,
    pub throttle: Option<Arc<parking_lot::RwLock<BucketThrottle>>>,
    pub ctx: CancellationToken, // request context
    pub last_err: Option<s3lite_errkit::Shared>, // last error reported, if this non-nil all reads will fail.
    pub monitor: Arc<Monitor>,
    pub opts: MonitorReaderOptions,
    phase: Phase,
}

/// Where a throttled read stands between two polls.
enum Phase {
    Idle,
    /// waiting for `tokens` bandwidth tokens, then `need` bytes may be read
    Waiting { wait: BoxFuture<'static, Result<()>>, need: usize, tokens: isize },
    Reading { need: usize, tokens: isize },
}

/// BucketOptions represents the bucket and optionally its replication target pair.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BucketOptions {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "ReplicationARN")]
    pub replication_arn: String, // This is optional, and not mandatory.
}

/// MonitorReaderOptions provides configurable options for monitor reader implementation.
#[derive(Debug, Clone, Default)]
pub struct MonitorReaderOptions {
    pub bucket_options: BucketOptions, // embedded
    pub header_size: isize,
}

impl MonitoredReader {
    /// How many bytes and tokens the next read may use (the header counts against the budget before the payload).
    fn budget(&mut self, limiter: &rate::Limiter, want: usize) -> (usize, isize) {
        let burst = limiter.burst() as isize; // maximum available tokens
        let mut need = want as isize; // number of bytes requested by caller
        let hdr = self.opts.header_size; // remaining header bytes
        let mut tokens: isize; // number of tokens to request

        if hdr > 0 {
            // available tokens go towards header first
            if hdr < burst {
                // all of header can be accommodated
                self.opts.header_size = 0;
                need = std::cmp::min(burst - hdr, need); // use remaining tokens towards payload
                tokens = need + hdr;
            } else {
                // part of header can be accommodated
                self.opts.header_size -= burst - 1;
                need = 1; // to ensure we read at least one byte for every Read
                tokens = burst;
            }
        } else {
            // all tokens go towards payload
            need = std::cmp::min(burst, need);
            tokens = need;
        }
        // reduce tokens requested according to availability
        let av = limiter.tokens() as isize;
        if av < tokens && av > 0 {
            tokens = av;
            need = std::cmp::min(tokens, need);
        }
        (need as usize, tokens)
    }

    /// Reads at most `need` bytes from the source; a failure is remembered and fails every later read.
    fn poll_source(&mut self, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>, need: usize) -> Poll<std::io::Result<usize>> {
        let mut sub = ReadBuf::new(buffer.initialize_unfilled_to(need));
        let polled = Pin::new(&mut self.inner).poll_read(cx, &mut sub);
        let n = sub.filled().len();
        if let Err(error) = ready!(polled) {
            self.last_err = Some(s3lite_errkit::Shared::new(anyhow::Error::new(s3lite_errkit::dup_io(&error))));
            return Poll::Ready(Err(error));
        }
        buffer.advance(n);
        Poll::Ready(Ok(n))
    }

    /// Idle -> Waiting: works out the budget of this read and starts waiting for its tokens.
    fn start_wait(&mut self, throttle: &Arc<parking_lot::RwLock<BucketThrottle>>, want: usize) -> std::io::Result<Phase> {
        if let Some(error) = &self.last_err {
            return Err(std::io::Error::other(error.error()));
        }
        let limiter = throttle.read().limiter.clone();
        let (need, tokens) = self.budget(&limiter, want);
        let ctx = self.ctx.clone();
        let wait: BoxFuture<'static, Result<()>> = Box::pin(async move { limiter.wait_n(&ctx, tokens).await });
        Ok(Phase::Waiting { wait, need, tokens })
    }

    /// Waiting -> Reading once the tokens are granted; a read that is still waiting keeps its phase.
    fn poll_waiting(&mut self, cx: &mut Context<'_>, mut wait: BoxFuture<'static, Result<()>>, need: usize, tokens: isize) -> Poll<std::io::Result<()>> {
        match wait.as_mut().poll(cx) {
            Poll::Pending => {
                self.phase = Phase::Waiting { wait, need, tokens };
                Poll::Pending
            }
            Poll::Ready(granted) => {
                granted.map_err(std::io::Error::other)?;
                self.phase = Phase::Reading { need, tokens };
                Poll::Ready(Ok(()))
            }
        }
    }

    /// Reading -> Idle: reads the granted bytes and books them; a read that is still pending keeps its phase.
    fn poll_reading(&mut self, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>, need: usize, tokens: isize) -> Poll<std::io::Result<()>> {
        let polled = self.poll_source(cx, buffer, need);
        if polled.is_pending() {
            self.phase = Phase::Reading { need, tokens };
        }
        let read = ready!(polled)?;
        if read > 0 {
            self.monitor.update_measurement(&self.opts.bucket_options, tokens as u64);
        }
        Poll::Ready(Ok(()))
    }
}

/// Throttled read: the bandwidth tokens for the read are awaited first (`Waiting`), then the bytes are read. The end
/// of the stream is a read of zero bytes.
impl AsyncRead for MonitoredReader {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let Some(throttle) = this.throttle.clone() else {
            return Pin::new(&mut this.inner).poll_read(cx, buffer);
        };
        loop {
            // each arm leaves the phase the next poll continues from; a pending poll puts its own phase back
            match std::mem::replace(&mut this.phase, Phase::Idle) {
                Phase::Idle => this.phase = this.start_wait(&throttle, buffer.remaining())?,
                Phase::Waiting { wait, need, tokens } => ready!(this.poll_waiting(cx, wait, need, tokens))?,
                Phase::Reading { need, tokens } => return this.poll_reading(cx, buffer, need, tokens),
            }
        }
    }
}

/// NewMonitoredReader returns reference to a monitored reader that throttles reads to configured bandwidth for the
/// bucket.
pub fn new_monitored_reader(ctx: CancellationToken, monitor: Arc<Monitor>, inner: Box<dyn AsyncRead + Send + Unpin>, options: MonitorReaderOptions) -> MonitoredReader {
    let reader = MonitoredReader {
        inner: inner,
        throttle: monitor.throttle(&options.bucket_options),
        monitor: monitor.clone(),
        opts: options.clone(),
        ctx,
        last_err: None,
        phase: Phase::Idle,
    };
    reader.monitor.init(&options.bucket_options);
    reader
}

#[cfg(test)]
#[path = "reader_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "reader_cancellation_regression_tests.rs"]
mod cancellation_regression_tests;
