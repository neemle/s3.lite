//! vendor shim `pbzip2` (owner: G3) -- stand-in for github.com/cosnicolaou/pbzip2.
//!
//! Go's pbzip2 decompresses bzip2 blocks concurrently.  This shim decompresses sequentially with the
//! `bzip2` crate (`MultiBzDecoder`, so concatenated streams work like Go's), honours context
//! cancellation, and uses the ConcurrencyPool only as a counting limiter around each read call.
//! TODO(port): real block-parallel decompression (BZConcurrency is accepted and ignored).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::io::Read;
use std::sync::{Condvar, Mutex as StdMutex};
use tokio_util::sync::CancellationToken;

// ---- ConcurrencyPool ---------------------------------------------------------------------------

struct PoolInner {
    limit: usize,
    used: StdMutex<usize>,
    cv: Condvar,
}

/// ConcurrencyPool limits the number of concurrently running decompressions across readers.
#[derive(Clone)]
pub struct ConcurrencyPool {
    inner: Arc<PoolInner>,
}

/// CreateConcurrencyPool creates a pool with the given maximum concurrency (min 1).
pub fn CreateConcurrencyPool(n: usize) -> ConcurrencyPool {
    ConcurrencyPool { inner: Arc::new(PoolInner { limit: std::cmp::max(n, 1), used: StdMutex::new(0), cv: Condvar::new() }) }
}

impl ConcurrencyPool {
    pub fn Cap(&self) -> usize {
        self.inner.limit
    }

    fn acquire(&self) -> PoolGuard {
        let mut used = self.inner.used.lock().unwrap();
        while *used >= self.inner.limit {
            used = self.inner.cv.wait(used).unwrap();
        }
        *used += 1;
        PoolGuard { inner: self.inner.clone() }
    }
}

struct PoolGuard {
    inner: Arc<PoolInner>,
}

impl Drop for PoolGuard {
    fn drop(&mut self) {
        let mut used = self.inner.used.lock().unwrap();
        *used -= 1;
        self.inner.cv.notify_one();
    }
}

// ---- options -----------------------------------------------------------------------------------

/// One decompression option (BZConcurrency, BZConcurrencyPool).
#[derive(Clone)]
pub enum DecompressionOption {
    Concurrency(i32),
    Pool(ConcurrencyPool),
}

/// Resolved decompression options.
#[derive(Clone, Default)]
pub struct DecompressionOpts {
    pub concurrency: i32,
    pub pool: Option<ConcurrencyPool>,
}

/// BZConcurrency sets the number of goroutines (threads) used for decompression.
pub fn BZConcurrency(n: i32) -> DecompressionOption {
    DecompressionOption::Concurrency(n)
}

/// BZConcurrencyPool sets a shared ConcurrencyPool.
pub fn BZConcurrencyPool(p: ConcurrencyPool) -> DecompressionOption {
    DecompressionOption::Pool(p)
}

/// DecompressionOptions collects options for NewReader.
pub fn DecompressionOptions(opts: Vec<DecompressionOption>) -> DecompressionOpts {
    let mut o = DecompressionOpts::default();
    for opt in opts {
        match opt {
            DecompressionOption::Concurrency(n) => o.concurrency = n,
            DecompressionOption::Pool(p) => o.pool = Some(p),
        }
    }
    o
}

// ---- Reader ------------------------------------------------------------------------------------

pub struct Reader<R: Read> {
    ctx: CancellationToken,
    dec: bzip2::read::MultiBzDecoder<R>,
    pool: Option<ConcurrencyPool>,
}

/// NewReader returns a reader that decompresses the bzip2 data read from r.
/// Reads fail with an error once ctx is cancelled.
pub fn NewReader<R: Read + Send + 'static>(ctx: CancellationToken, r: R, opts: DecompressionOpts) -> Reader<R> {
    Reader { ctx, dec: bzip2::read::MultiBzDecoder::new(r), pool: opts.pool }
}

impl<R: Read> Read for Reader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.ctx.is_cancelled() {
            return Err(std::io::Error::new(std::io::ErrorKind::Other, "context canceled"));
        }
        let _guard = self.pool.as_ref().map(|p| p.acquire());
        self.dec.read(buf)
    }
}
