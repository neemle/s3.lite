use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use std::future::Future;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicI64, Ordering};
use futures::FutureExt;
use tokio_util::sync::CancellationToken;
use crate::domain::kernel::bpool;
use s3lite_sysio::disk;
use s3lite_rt::io::IoCloser;

/// What `writeChunk` managed to write and the write error that stopped it, if any.
pub(super) struct ChunkWrite {
    pub(super) nw: i64,
    pub(super) err: Option<std::io::Error>,
}
