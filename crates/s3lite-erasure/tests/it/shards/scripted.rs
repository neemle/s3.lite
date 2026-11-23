use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use s3lite_erasure::cmd::{
    DecodeRange, DecodeRequest, EncodeSink, Erasure, ReadAt, ReadPlan, ReaderAtShared,
    ShardFileSpec, ShardIo, ShardWriter, close_bitrot_writers, new_bitrot_writer, new_erasure,
    new_streaming_bitrot_writer_buffer,
};
use s3lite_types::domain::types::{ErasureError, RequestError};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use crate::shards::behaviour::Behaviour;

pub(super) struct Scripted {
    pub(super) shard: Vec<u8>,
    pub(super) behaviour: Behaviour,
    pub(super) reads: Arc<AtomicUsize>,
    pub(super) closes: Arc<AtomicUsize>,
}

#[async_trait::async_trait]
impl ReadAt for Scripted {
    async fn read_at(&mut self, buffer: &mut [u8], offset: i64) -> anyhow::Result<usize> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let limit = match self.behaviour {
            Behaviour::Fail(error) => return Err(error.into()),
            Behaviour::Serve => buffer.len(),
            Behaviour::ServeAtMost(limit) => limit.min(buffer.len()),
        };
        let start = offset as usize;
        let end = (start + limit).min(self.shard.len());
        buffer[..end - start].copy_from_slice(&self.shard[start..end]);
        Ok(end - start)
    }

    async fn close(&mut self) {
        self.closes.fetch_add(1, Ordering::SeqCst);
    }
}
