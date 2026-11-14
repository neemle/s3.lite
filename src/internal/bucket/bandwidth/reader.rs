//! PORT OF go-src/internal/bucket/bandwidth/reader.go (107 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio_util::sync::CancellationToken;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// MonitoredReader represents a throttled reader subject to bandwidth monitoring
pub struct MonitoredReader {
    pub r: Box<dyn AsyncRead + Send + Unpin>,
    pub throttle: Option<Arc<parking_lot::RwLock<bucketThrottle>>>,
    pub ctx: CancellationToken, // request context
    pub lastErr: Option<anyhow::Error>, // last error reported, if this non-nil all reads will fail.
    pub m: Arc<Monitor>,
    pub opts: MonitorReaderOptions,
}

/// BucketOptions represents the bucket and optionally its replication target pair.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BucketOptions {
    pub Name: String,
    pub ReplicationARN: String, // This is optional, and not mandatory.
}

/// MonitorReaderOptions provides configurable options for monitor reader implementation.
#[derive(Debug, Clone, Default)]
pub struct MonitorReaderOptions {
    pub BucketOptions: BucketOptions, // embedded
    pub HeaderSize: isize,
}

impl MonitoredReader {
    /// Read implements a throttled read
    // Go returns (n, err); here Ok(n) / Err(e). EOF is surfaced as Err("EOF") like io.EOF.
    pub async fn Read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let throttle = match &self.throttle {
            None => {
                let n = self.r.read(buf).await?;
                if n == 0 && !buf.is_empty() {
                    return Err(anyhow!("EOF"));
                }
                return Ok(n);
            }
            Some(t) => t.clone(),
        };
        if let Some(e) = &self.lastErr {
            return Err(crate::internal::ioutil::OwnedError(e));
        }
        let limiter = throttle.read().Limiter.clone().unwrap();
        let b = limiter.Burst() as isize; // maximum available tokens
        let mut need = buf.len() as isize; // number of bytes requested by caller
        let hdr = self.opts.HeaderSize; // remaining header bytes
        let mut tokens: isize; // number of tokens to request

        if hdr > 0 {
            // available tokens go towards header first
            if hdr < b {
                // all of header can be accommodated
                self.opts.HeaderSize = 0;
                need = std::cmp::min(b - hdr, need); // use remaining tokens towards payload
                tokens = need + hdr;
            } else {
                // part of header can be accommodated
                self.opts.HeaderSize -= b - 1;
                need = 1; // to ensure we read at least one byte for every Read
                tokens = b;
            }
        } else {
            // all tokens go towards payload
            need = std::cmp::min(b, need);
            tokens = need;
        }
        // reduce tokens requested according to availability
        let av = limiter.Tokens() as isize;
        if av < tokens && av > 0 {
            tokens = av;
            need = std::cmp::min(tokens, need);
        }
        limiter.WaitN(&self.ctx, tokens).await?;
        let n = match self.r.read(&mut buf[..need as usize]).await {
            Ok(0) if need > 0 => {
                self.lastErr = Some(anyhow!("EOF"));
                return Err(anyhow!("EOF"));
            }
            Ok(n) => n,
            Err(e) => {
                self.lastErr = Some(crate::internal::ioutil::OwnedError(&e));
                return Err(e.into());
            }
        };
        self.m.updateMeasurement(&self.opts.BucketOptions, tokens as u64);
        Ok(n)
    }
}

/// NewMonitoredReader returns reference to a monitored reader that throttles reads to configured bandwidth for the
/// bucket.
pub fn NewMonitoredReader(ctx: CancellationToken, m: Arc<Monitor>, r: Box<dyn AsyncRead + Send + Unpin>, opts: MonitorReaderOptions) -> MonitoredReader {
    let reader = MonitoredReader {
        r,
        throttle: m.throttle(&opts.BucketOptions),
        m: m.clone(),
        opts: opts.clone(),
        ctx,
        lastErr: None,
    };
    reader.m.init(&opts.BucketOptions);
    reader
}

// A MonitoredReader is an io.Reader (Go: it has Read(buf) (int, error)); EOF is the io.EOF sentinel.
#[async_trait::async_trait]
impl crate::vendor::io::Reader for MonitoredReader {
    async fn Read(&mut self, p: &mut [u8]) -> Result<usize> {
        MonitoredReader::Read(self, p).await
    }
}
