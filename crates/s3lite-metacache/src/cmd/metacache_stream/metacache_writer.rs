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
use crate::cmd::metacache_stream::constants::METACACHE_STREAM_VERSION;
use crate::cmd::metacache_stream::metacache_stream_functions::{new_s2_stream_writer, stream_entries};
use crate::cmd::metacache_stream::walk_dir_writer::WalkDirWriter;
use crate::cmd::metacache_stream::mem_sink::MemSink;
use crate::cmd::metacache_stream::metacache_writer_inner::MetacacheWriterInner;
use crate::cmd::metacache_stream::shared_writer_inner::SharedWriterInner;
use crate::cmd::metacache_stream::writer_state::WriterState;

// metacacheWriter provides a serializer of metacache objects.
pub struct MetacacheWriter {
    pub(super) stream_err: Arc<std::sync::Mutex<Option<Error>>>,
    pub(super) state: WriterState,
    pub(super) block_size: usize,
    pub(super) stream_wg: Option<tokio::task::JoinHandle<()>>,
    pub reuse_blocks: bool,
}

impl MetacacheWriter {
// openWriter creates the s2 + msgp writers and writes the stream version when that did not happen yet.
    async fn open_writer(&mut self) -> Result<SharedWriterInner> {
        let out = match std::mem::replace(&mut self.state, WriterState::Closed) {
            WriterState::Open(mw) => {
                self.state = WriterState::Open(mw.clone());
                return Ok(mw);
            }
            WriterState::Closed => return Err(anyhow!("metacacheWriter: closed")),
            WriterState::Idle(out) => out,
        };
        let sink = MemSink::default();
        let inner = MetacacheWriterInner { enc: new_s2_stream_writer(sink.clone(), self.block_size), sink, out };
        let mw = Arc::new(tokio::sync::Mutex::new(inner));
        let version = msgp::append_uint8(Vec::new(), METACACHE_STREAM_VERSION);
        // the version byte stays in the buffer of the encoder: nothing is written to the output yet
        mw.lock().await.buffer(&version).await;
        self.state = WriterState::Open(mw.clone());
        Ok(mw)
    }

// closeWriter flushes the stream and closes the s2 writer.
    async fn close_writer(&mut self, mw: SharedWriterInner) -> Result<()> {
        let mut guard = mw.lock().await;
        let stream_error = self.stream_err.lock().unwrap().take();
        let error = match stream_error {
            Some(stream_error) => Some(stream_error),
            None => guard.end_stream().await.err(),
        };
        // defer: cerr := s2w.Close()
        let close_error = guard.close_encoder().await;
        match error.or(close_error) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

// write one or more objects to the stream in order.
    // It is favorable to send as many objects as possible in a single write,
    // but no more than math.MaxUint32
    pub async fn write(&mut self, objs: Vec<MetaCacheEntry>) -> Result<()> {
        if objs.is_empty() {
            return Ok(());
        }
        let mw = self.open_writer().await?;
        let mut guard = mw.lock().await;
        for object in objs {
            if object.listing_set.is_some() {
                return Err(anyhow!("metacacheWriter: unresolved listing entry"));
            }
            if object.name.is_empty() {
                return Err(anyhow!("metacacheWriter: no name provided"));
            }
            guard.write_entry(object, self.reuse_blocks).await?;
        }

        Ok(())
    }

// stream entries to the output.
    // The returned channel should be closed when done.
    // Any error is reported when closing the metacacheWriter.
    pub async fn stream(&mut self) -> Result<Sender<MetaCacheEntry>> {
        let mw = self.open_writer().await?;
        let (objs, receiver) = tokio::sync::mpsc::channel::<MetaCacheEntry>(100);
        *self.stream_err.lock().unwrap() = None;
        let stream_err = self.stream_err.clone();
        self.stream_wg = Some(tokio::spawn(stream_entries(receiver, mw, stream_err, self.reuse_blocks)));

        Ok(objs)
    }

// Close and release resources.
    pub async fn close(&mut self) -> Result<()> {
        let WriterState::Open(mw) = &self.state else { return Ok(()) };
        let mw = mw.clone();
        if let Some(wg) = self.stream_wg.take() {
            let _ = wg.await;
        }
        let error = self.close_writer(mw).await;
        self.state = WriterState::Closed;
        error
    }

// Reset and start writing to new writer.
    // Close must have been called before this.
    pub fn reset(&mut self, out: WalkDirWriter) {
        *self.stream_err.lock().unwrap() = None;
        self.state = WriterState::Idle(out);
    }
}
