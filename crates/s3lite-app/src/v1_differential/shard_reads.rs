//! Which shards a read takes first: the server prefers those of local drives.

use super::shard_support::{new_coder, old_coder, pattern};
use s3lite_ctx::Ctx;
use s3lite_erasure::cmd::{DecodeRange, DecodeRequest, ReadAt, ReadPlan, ReaderAtShared};
use s3lite_erasure::prelude::Result;
use s3lite_stored_model::{ShardSource, ShardState};
use std::sync::{Arc, Mutex};

const PART: usize = 50;

/// A shard reader that notes that it was read.
struct Noted {
    shard: Vec<u8>,
    index: usize,
    log: Arc<Mutex<Vec<usize>>>,
}

#[async_trait::async_trait]
impl ReadAt for Noted {
    async fn read_at(&mut self, buffer: &mut [u8], offset: i64) -> Result<usize> {
        self.log.lock().unwrap().push(self.index);
        let from = offset as usize;
        buffer.copy_from_slice(&self.shard[from..from + buffer.len()]);
        Ok(buffer.len())
    }

    async fn close(&mut self) {}
}

fn noted(shards: Vec<Vec<u8>>, log: &Arc<Mutex<Vec<usize>>>) -> Vec<Option<ReaderAtShared>> {
    let reader = |(index, shard): (usize, Vec<u8>)| {
        let noted: Box<dyn ReadAt> = Box::new(Noted {
            shard,
            index,
            log: log.clone(),
        });
        Some(Arc::new(tokio::sync::Mutex::new(noted)))
    };
    shards.into_iter().enumerate().map(reader).collect()
}

/// The shards the server reads to serve a part of a 2+2 set.
async fn read_by_the_server(prefer: &[bool]) -> Vec<usize> {
    let old = old_coder(2, 2);
    let part = pattern(PART);
    let shards = old.encode_data(&Ctx::background(), &part).unwrap();
    let log = Arc::default();
    let request = DecodeRequest {
        range: DecodeRange {
            offset: 0,
            length: PART as i64,
        },
        plan: ReadPlan {
            total_length: PART as i64,
            prefer,
        },
    };
    let mut served = Vec::new();
    old.decode_value(&Ctx::background(), &mut served, noted(shards, &log), &request).await;
    assert_eq!(served, part);
    let mut read = log.lock().unwrap().clone();
    read.sort_unstable();
    read
}

#[tokio::test]
async fn the_server_reads_preferred_shards_before_the_others() {
    assert_eq!(read_by_the_server(&[]).await, [0, 1]);
    assert_eq!(read_by_the_server(&[false, false, true, true]).await, [2, 3]);
}

/// The shards a whole-part read of the crate asks: those whose damage it notices.
fn read_by_the_crate(prefer: &[bool]) -> Vec<usize> {
    let new = new_coder(2, 2);
    let notices = |damaged: &usize| {
        let mut files = new.encode_part(&pattern(PART)).unwrap();
        files[*damaged][40] ^= 1;
        let shards: Vec<_> = files.iter().map(|file| ShardSource::Drive(file)).collect();
        let read = new.decode_range_preferring(PART as u64, 0..PART as u64, &shards, prefer);
        read.unwrap().states[*damaged] == ShardState::Damaged
    };
    (0..4).filter(notices).collect()
}

#[tokio::test]
async fn both_read_the_same_shards_under_every_preference() {
    for mask in 0..16u32 {
        let prefer: Vec<_> = (0..4).map(|i| mask & (1 << i) != 0).collect();
        let old = read_by_the_server(&prefer).await;
        assert_eq!(read_by_the_crate(&prefer), old, "{mask:04b}");
    }
}
