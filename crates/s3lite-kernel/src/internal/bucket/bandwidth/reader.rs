//! PORT OF go-src/internal/bucket/bandwidth/reader.go (107 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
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
    pub r: Box<dyn AsyncRead + Send + Unpin>,
    pub throttle: Option<Arc<parking_lot::RwLock<BucketThrottle>>>,
    pub ctx: CancellationToken, // request context
    pub last_err: Option<s3lite_errkit::Shared>, // last error reported, if this non-nil all reads will fail.
    pub m: Arc<Monitor>,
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
        let b = limiter.burst() as isize; // maximum available tokens
        let mut need = want as isize; // number of bytes requested by caller
        let hdr = self.opts.header_size; // remaining header bytes
        let mut tokens: isize; // number of tokens to request

        if hdr > 0 {
            // available tokens go towards header first
            if hdr < b {
                // all of header can be accommodated
                self.opts.header_size = 0;
                need = std::cmp::min(b - hdr, need); // use remaining tokens towards payload
                tokens = need + hdr;
            } else {
                // part of header can be accommodated
                self.opts.header_size -= b - 1;
                need = 1; // to ensure we read at least one byte for every Read
                tokens = b;
            }
        } else {
            // all tokens go towards payload
            need = std::cmp::min(b, need);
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
        let polled = Pin::new(&mut self.r).poll_read(cx, &mut sub);
        let n = sub.filled().len();
        if let Err(e) = ready!(polled) {
            self.last_err = Some(s3lite_errkit::Shared::new(anyhow::Error::new(s3lite_errkit::dup_io(&e))));
            return Poll::Ready(Err(e));
        }
        buffer.advance(n);
        Poll::Ready(Ok(n))
    }

    /// Idle -> Waiting: works out the budget of this read and starts waiting for its tokens.
    fn start_wait(&mut self, throttle: &Arc<parking_lot::RwLock<BucketThrottle>>, want: usize) -> std::io::Result<()> {
        if let Some(e) = &self.last_err {
            return Err(std::io::Error::other(e.error()));
        }
        let limiter = throttle.read().limiter.clone().unwrap();
        let (need, tokens) = self.budget(&limiter, want);
        let ctx = self.ctx.clone();
        let wait: BoxFuture<'static, Result<()>> = Box::pin(async move { limiter.wait_n(&ctx, tokens).await });
        self.phase = Phase::Waiting { wait, need, tokens };
        Ok(())
    }

    /// Waiting -> Reading once the tokens are granted.
    fn poll_wait(&mut self, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let Phase::Waiting { wait, need, tokens } = &mut self.phase else {
            return Poll::Ready(Ok(()));
        };
        let (need, tokens) = (*need, *tokens);
        let granted = ready!(wait.as_mut().poll(cx));
        self.phase = if granted.is_ok() { Phase::Reading { need, tokens } } else { Phase::Idle };
        Poll::Ready(granted.map_err(std::io::Error::other))
    }

    /// Reading -> Idle: reads the granted bytes and books them.
    fn poll_reading(&mut self, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let Phase::Reading { need, tokens } = &self.phase else {
            return Poll::Ready(Ok(()));
        };
        let (need, tokens) = (*need, *tokens);
        let read = ready!(self.poll_source(cx, buffer, need));
        self.phase = Phase::Idle;
        if read? > 0 {
            self.m.update_measurement(&self.opts.bucket_options, tokens as u64);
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
            return Pin::new(&mut this.r).poll_read(cx, buffer);
        };
        loop {
            match this.phase {
                Phase::Idle => this.start_wait(&throttle, buffer.remaining())?,
                Phase::Waiting { .. } => ready!(this.poll_wait(cx))?,
                Phase::Reading { .. } => return this.poll_reading(cx, buffer),
            }
        }
    }
}

/// NewMonitoredReader returns reference to a monitored reader that throttles reads to configured bandwidth for the
/// bucket.
pub fn new_monitored_reader(ctx: CancellationToken, m: Arc<Monitor>, r: Box<dyn AsyncRead + Send + Unpin>, options: MonitorReaderOptions) -> MonitoredReader {
    let reader = MonitoredReader {
        r,
        throttle: m.throttle(&options.bucket_options),
        m: m.clone(),
        opts: options.clone(),
        ctx,
        last_err: None,
        phase: Phase::Idle,
    };
    reader.m.init(&options.bucket_options);
    reader
}
