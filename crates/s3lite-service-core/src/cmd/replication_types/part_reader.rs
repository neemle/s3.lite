use crate::cmd::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use parking_lot::RwLock as PLRwLock;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::http as xhttp;
use crate::{admin_types, s3_client};
use crate::internal::{amztime, auth, crypto, hash, kms, logger};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock;
use crate::internal::bucket::{lifecycle, replication, versioning};
use crate::internal::config::storageclass;
use crate::s3_client::pkg::{encrypt, tags};
use chrono::{DateTime, Utc};
use crate::admin_types::ProxyMetric;

// Go's io.LimitReader(r, n) over a borrowed io.Reader, as the synchronous Read + Send source hash::NewReader wants.
// TODO(port): the borrow is erased (the hash reader is consumed by PutObjectPart before `r` goes out of scope) and
// each read blocks the current thread on the async source.
pub struct PartReader {
    pub(super) source: *mut (dyn tokio::io::AsyncRead + Send + Unpin + 'static),
    pub(super) remaining: i64,
}

impl PartReader {
    pub fn new(source: &mut (dyn tokio::io::AsyncRead + Send + Unpin), n: i64) -> PartReader {
        let source_pointer: *mut (dyn tokio::io::AsyncRead + Send + Unpin + 'static) = unsafe { std::mem::transmute(source as *mut (dyn tokio::io::AsyncRead + Send + Unpin)) };
        PartReader { source: source_pointer, remaining: n }
    }
}

impl std::io::Read for PartReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.remaining <= 0 || buffer.is_empty() {
            return Ok(0);
        }
        let max = std::cmp::min(buffer.len() as i64, self.remaining) as usize;
        let source: &mut (dyn tokio::io::AsyncRead + Send + Unpin) = unsafe { &mut *self.source };
        let n = s3lite_rt::block_on(tokio::io::AsyncReadExt::read(source, &mut buffer[..max]))?;
        self.remaining -= n as i64;
        Ok(n)
    }
}

impl hash::AnyReader for PartReader {}

unsafe impl Send for PartReader {}
