use s3lite_msgp as msgp;
use s3lite_s2 as s2;
use crate::cmd::metacache_entries::{MetaCacheEntries, MetaCacheEntriesSorted, MetaCacheEntry};
use s3lite_types::cmd::{meta_data_pool_get, meta_data_pool_put};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::io::Read;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc::{Receiver, Sender};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use futures::future::BoxFuture;

// bytesBufferWriter is a shared in-memory io.Writer (stand-in for bytebufferpool.ByteBuffer as writer).
#[derive(Clone, Default)]
pub struct BytesBufferWriter(pub Arc<std::sync::Mutex<Vec<u8>>>);

impl tokio::io::AsyncWrite for BytesBufferWriter {
    fn poll_write(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buffer: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        self.0.lock().unwrap().extend_from_slice(buffer);
        std::task::Poll::Ready(Ok(buffer.len()))
    }
    fn poll_flush(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}
