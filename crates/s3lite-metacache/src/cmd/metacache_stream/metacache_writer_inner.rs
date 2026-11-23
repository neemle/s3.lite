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
use crate::cmd::metacache_stream::s2_stream_writer::S2StreamWriter;
use crate::cmd::metacache_stream::walk_dir_writer::WalkDirWriter;
use crate::cmd::metacache_stream::mem_sink::MemSink;

// metacacheWriterInner is the s2 writer + msgp writer pair (w.mw) together with the output.
pub(crate) struct MetacacheWriterInner {
    pub enc: S2StreamWriter,
    pub sink: MemSink,
    pub out: WalkDirWriter,
}

impl MetacacheWriterInner {
// drain moves compressed data produced so far to the output.
    pub(super) async fn drain(&mut self) -> Result<()> {
        let bytes = std::mem::take(&mut *self.sink.0.lock().unwrap());
        if !bytes.is_empty() {
            self.out.write_all(&bytes).await?;
        }
        Ok(())
    }

// buffer feeds one encoded msgp element to the s2 writer, which compresses into memory: that cannot fail while the
    // writer is open (a closed stream is never written to), and nothing reaches the output before `drain`.
    pub(super) async fn buffer(&mut self, bytes: &[u8]) {
        let _ = self.enc.write_from(bytes).await;
    }

// put feeds one encoded msgp element to the s2 writer and moves what it compressed to the output.
    pub(super) async fn put(&mut self, bytes: &[u8]) -> Result<()> {
        self.buffer(bytes).await;
        self.drain().await
    }

pub(crate) async fn write_bool(&mut self, value: bool) -> Result<()> {
        self.put(&msgp::append_bool(Vec::new(), value)).await
    }

pub(crate) async fn write_string(&mut self, text: &str) -> Result<()> {
        self.put(&msgp::append_string_from_bytes(Vec::with_capacity(text.len() + 5), text.as_bytes())).await
    }

pub(crate) async fn write_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        self.put(&msgp::append_bytes(Vec::with_capacity(bytes.len() + 5), bytes)).await
    }

// endStream writes the end of stream marker and hands the buffered data to the output (blocks are only cut when
    // full or on close, exactly like the Go s2 writer).
    pub(super) async fn end_stream(&mut self) -> Result<()> {
        self.write_bool(false).await?;
        self.drain().await
    }

// closeEncoder closes the s2 writer and forwards what is left to the output.
    // Returns the first error of closing, draining and flushing the output.
    pub(super) async fn close_encoder(&mut self) -> Option<Error> {
        let close_error = self.enc.close().await.err();
        let drain_error = self.drain().await.err();
        let flush_error: Option<Error> = self.out.flush().await.err().map(Into::into);
        close_error.or(drain_error).or(flush_error)
    }

// writeEntry writes one entry of the stream and gives its metadata back to the pool when it is reusable.
    pub(super) async fn write_entry(&mut self, entry: MetaCacheEntry, reuse_blocks: bool) -> Result<()> {
        // Indicate EOS
        self.write_bool(true).await?;
        self.write_string(&entry.name).await?;
        let error = self.write_bytes(&entry.metadata).await;
        if reuse_blocks || entry.reusable {
            meta_data_pool_put(entry.metadata);
        }
        error
    }
}
