use crate::cmd::ReadAt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use crate::it_tests::shards::behaviour::Behaviour;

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
