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

// A borrowed *GetObjectReader as the tokio AsyncRead that bandwidth.NewMonitoredReader wants.
// TODO(port): the borrow is erased; the caller keeps `gr` alive (and calls gr.Close()) after the monitored reader is done.
pub struct GrAsyncRead {
    gr: *mut GetObjectReader,
}

impl GrAsyncRead {
    pub fn new(gr: &mut GetObjectReader) -> GrAsyncRead {
        GrAsyncRead { gr: gr as *mut GetObjectReader }
    }
}

impl tokio::io::AsyncRead for GrAsyncRead {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        // SAFETY: the caller keeps `gr` alive until the monitored reader is done (see above).
        std::pin::Pin::new(unsafe { &mut *self.gr }).poll_read(cx, buffer)
    }
}

unsafe impl Send for GrAsyncRead {}
