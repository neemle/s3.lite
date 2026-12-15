//! Damage a decode or a heal can only meet through the public reader contract (truncated shards, a reader that ends
//! early, a set of readers that does not match the coder) and the format of a set whose drives sit on one host.
#[path = "it/common.rs"]
mod common;

use common::{Drive, apis, ctx, drive_host, open_drive, sys};
use s3lite_erasure::cmd::{
    DecodeRange, DecodeRequest, Erasure, FormatLayout, ReadAt, ReadPlan, ReaderAtShared, ShardWriter, init_format_erasure, new_erasure,
};
use s3lite_types::cmd::{StorageError, new_endpoint};
use s3lite_xl_storage::cmd::{new_xl_storage, new_xl_storage_disk_id_check};
use std::sync::Arc;

const BLOCK: i64 = 128;

/// One shard in memory; `end` is what the reader answers once the bytes are used up.
struct Shard {
    bytes: Vec<u8>,
    end: Option<std::io::ErrorKind>,
}

#[async_trait::async_trait]
impl ReadAt for Shard {
    async fn read_at(&mut self, buffer: &mut [u8], offset: i64) -> anyhow::Result<usize> {
        let start = (offset as usize).min(self.bytes.len());
        let length = buffer.len().min(self.bytes.len() - start);
        buffer[..length].copy_from_slice(&self.bytes[start..start + length]);
        match self.end {
            Some(kind) if length == 0 => Err(std::io::Error::from(kind).into()),
            _ => Ok(length),
        }
    }

    async fn close(&mut self) {}
}

fn coder() -> Erasure {
    new_erasure(&ctx(), 4, 2, BLOCK).unwrap()
}

fn payload() -> Vec<u8> {
    (0..BLOCK).map(|index| (index * 7 % 251) as u8).collect()
}

fn whole_shards() -> Vec<Shard> {
    let shards = coder().encode_data(&ctx(), &payload()).unwrap();
    shards.into_iter().map(|bytes| Shard { bytes, end: None }).collect()
}

fn shared(shards: Vec<Shard>) -> Vec<Option<ReaderAtShared>> {
    let boxed = shards.into_iter().map(|shard| Box::new(shard) as Box<dyn ReadAt>);
    boxed.map(|shard| Some(Arc::new(tokio::sync::Mutex::new(shard)))).collect()
}

async fn decode(shards: Vec<Shard>) -> (Vec<u8>, i64, Option<anyhow::Error>) {
    let request = DecodeRequest { range: DecodeRange { offset: 0, length: BLOCK }, plan: ReadPlan { total_length: BLOCK, prefer: &[] } };
    let mut out = Vec::new();
    let (written, error) = coder().decode_value(&ctx(), &mut out, shared(shards), &request).await;
    (out, written, error)
}

#[tokio::test]
async fn a_truncated_shard_is_rebuilt_and_reported_as_corrupt() {
    for end in [None, Some(std::io::ErrorKind::UnexpectedEof)] {
        let mut shards = whole_shards();
        shards[1].bytes.truncate(5);
        shards[1].end = end;
        let (out, written, error) = decode(shards).await;
        assert_eq!(out, payload(), "the parity replaces the truncated shard ({end:?})");
        assert_eq!(written, BLOCK);
        assert!(s3lite_errkit::has(&error.unwrap(), &StorageError::FileCorrupt), "{end:?}");
    }
}

#[tokio::test]
async fn readers_that_do_not_match_the_coder_are_refused() {
    let mut shards = whole_shards();
    shards.truncate(5);
    shards[0].bytes.clear();
    let (out, written, error) = decode(shards).await;
    assert!(out.is_empty(), "nothing is served from a set of five readers for six shards");
    assert_eq!(written, -1);
    assert!(error.is_some());

    let mut shards = whole_shards();
    shards.truncate(5);
    let mut writers: Vec<Option<ShardWriter>> = (0..6).map(|_| None).collect();
    let plan = ReadPlan { total_length: BLOCK, prefer: &[] };
    assert!(coder().heal(&ctx(), &mut writers, shared(shards), &plan).await.is_err());
    assert_eq!(writers.len(), 6, "the caller gets its writers back");
}

fn drive_on(host: &str, disk: i64) -> Drive {
    let mut drive = open_drive("hosts", disk);
    if !host.is_empty() {
        let mut named = new_endpoint(&format!("http://{host}:9000{}", drive.dir.display())).unwrap();
        named.pool_idx = 0;
        named.set_idx = 0;
        named.disk_idx = disk;
        let storage = new_xl_storage(named, false, drive_host(), sys()).unwrap();
        drive.disk = new_xl_storage_disk_id_check(storage, false);
    }
    drive
}

#[tokio::test]
async fn a_set_that_crowds_one_host_is_still_formatted() {
    // Parity 2 of 4: three drives on one host are more than a host failure may take, which is a warning, not an error.
    for hosts in [["", "", "", "node1"], ["node1", "node1", "node1", ""], ["node1", "node1", "node2", "node2"]] {
        let drives: Vec<Drive> = hosts.iter().zip(0..).map(|(host, disk)| drive_on(host, disk)).collect();
        let layout = FormatLayout { set_count: 1, set_drive_count: 4, deployment_id: "" };
        let format = init_format_erasure(&ctx(), &apis(&drives), &layout, &sys()).await.unwrap();
        assert_eq!(format.erasure.sets.len(), 1);
        for (disk, drive) in drives.iter().enumerate() {
            let stored = std::fs::read_to_string(drive.path(".s3lite.sys/format.json")).unwrap();
            assert!(stored.contains(&format!("\"this\":\"{}\"", format.erasure.sets[0][disk])), "{hosts:?} drive {disk}: {stored}");
        }
    }
}
