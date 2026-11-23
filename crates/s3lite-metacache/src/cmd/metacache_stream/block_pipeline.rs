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
use crate::cmd::metacache_stream::bytes_buffer_writer::BytesBufferWriter;
use crate::cmd::metacache_stream::metacache_writer::MetacacheWriter;
use crate::cmd::metacache_stream::metacache_next_block_fn::MetacacheNextBlockFn;
use crate::cmd::metacache_stream::metacache_block::MetacacheBlock;

// BlockPipeline cuts the entries it receives into blocks and hands every finished block to nextBlock.
pub(super) struct BlockPipeline {
    pub(super) current: MetacacheBlock,
    pub(super) buf: BytesBufferWriter,
    pub(super) block: MetacacheWriter,
    pub(super) stream_err: Arc<std::sync::Mutex<Option<Error>>>,
    pub(super) next_block: MetacacheNextBlockFn,
}

impl BlockPipeline {
pub(super) async fn run(mut self, mut r#in: Receiver<MetaCacheEntry>, block_entries: usize) {
        let mut n: usize = 0;
        while let Some(entry) = r#in.recv().await {
            if entry.name.is_empty() || self.stream_err.lock().unwrap().is_some() {
                continue;
            }
            if self.current.first == "" {
                self.current.first = entry.name.clone();
            }

            n = self.cut_if_full(n, block_entries).await + 1;

            self.append(entry).await;
        }
        // The last block, even when it is the only one and empty.
        self.current.eos = true;
        self.finish_block().await;
        // defer block.Close()
        let _ = self.block.close().await;
    }

// cutIfFull finishes the block when it has all the entries it takes; returns the number of entries in the block.
    async fn cut_if_full(&mut self, n: usize, block_entries: usize) -> usize {
        if n as isize >= block_entries as isize - 1 {
            self.finish_block().await;
            return 0;
        }
        n
    }

// append writes the entry to the current block.
    async fn append(&mut self, entry: MetaCacheEntry) {
        let name = entry.name.clone();
        let written = self.block.write(vec![entry]).await;
        if written.is_ok() {
            self.current.last = name;
        }
        let mut stream_err = self.stream_err.lock().unwrap();
        *stream_err = stream_err.take().or(written.err());
    }

// finishBlock (closure in Go) hands the current block to nextBlock and starts the next one.
    async fn finish_block(&mut self) {
        let closed = self.block.close().await.err();
        let handed_over = self.hand_over_block().await.err();
        // The first error stays: a block that was stored after a failed one does not make the listing whole again.
        let mut stream_err = self.stream_err.lock().unwrap();
        *stream_err = stream_err.take().or(closed).or(handed_over);
        drop(stream_err);
        // Prepare for next
        self.current.n += 1;
        self.buf.0.lock().unwrap().clear();
        self.block.reset(Box::new(self.buf.clone()));
        self.current.first = String::new();
    }

// handOverBlock gives the block, whose stream was closed, to nextBlock.
    async fn hand_over_block(&mut self) -> Result<()> {
        self.current.data = self.buf.0.lock().unwrap().clone();
        (self.next_block)(&mut self.current).await
    }
}
