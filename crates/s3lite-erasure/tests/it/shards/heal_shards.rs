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
use crate::shards::constants::{BLOCK, SHARD, TOTAL};
use crate::shards::that_are::{encoded_to_memory, erasure, memory_writers, payload, serving, shards_of};
use crate::shards::behaviour::Behaviour;
use crate::shards::shelf::Shelf;
use crate::shards::failing_source::FailingSource;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_that_fails_stops_the_encode() {
    let (_, mut writers) = memory_writers(&[0, 1, 2, 3, 4, 5]);
    let mut buffer = vec![0u8; BLOCK as usize];
    let error = erasure().encode_value(&ctx(), &mut FailingSource, EncodeSink { writers: &mut writers, quorum: 5 }, &mut buffer).await.unwrap_err();
    assert!(error.to_string().contains("source is gone"));
    assert_eq!(writers.len(), TOTAL);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn missing_writers_below_the_write_quorum_fail_with_the_offline_count() {
    let (_, mut writers) = memory_writers(&[0, 1, 2]);
    let mut source = std::io::Cursor::new(payload(300));
    let mut buffer = vec![0u8; BLOCK as usize];
    let error = erasure().encode_value(&ctx(), &mut source, EncodeSink { writers: &mut writers, quorum: 4 }, &mut buffer).await.unwrap_err();
    assert!(error.to_string().contains("offline-disks=3/6"), "{error}");
    assert!(s3lite_errkit::has(&error, &ErasureError::WriteQuorum), "the start-up retry loop finds the sentinel: {error:?}");
}

/// A shard writer for a drive without the bucket and with a ring of 64 bytes: the drive refuses the file at once and the
/// second block of the stream finds the ring closed with that error.
fn doomed_writer(drive: &Drive) -> ShardWriter {
    let pool = Arc::new(s3lite_kernel::domain::kernel::bpool::new_byte_pool_cap(1, 64, 64));
    let io = ShardIo { drive_timeout: std::time::Duration::from_secs(30), pool };
    let spec = ShardFileSpec { origvolume: "no-such-bucket", volume: "no-such-bucket", file_path: "obj/part.1", length: 300, shard_size: SHARD as i64 };
    new_bitrot_writer(drive.api(), &spec, io)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_refuses_the_shard_is_dropped_and_the_write_quorum_decides() {
    let drives = open_drives("doomed", 2);
    let (buffers, mut writers) = memory_writers(&[2, 3, 4, 5]);
    writers[0] = Some(doomed_writer(&drives[0]));
    writers[1] = Some(doomed_writer(&drives[1]));
    let data = payload(300);
    let mut source = std::io::Cursor::new(data.clone());
    let mut buffer = vec![0u8; BLOCK as usize];
    let written = erasure().encode_value(&ctx(), &mut source, EncodeSink { writers: &mut writers, quorum: 4 }, &mut buffer).await.unwrap();
    assert_eq!(written, 300, "four good writers are the write quorum");
    assert!(writers[0].is_none() && writers[1].is_none(), "the failed writers are dropped from the set");
    assert!(writers[2..].iter().all(Option::is_some));
    let errs = close_bitrot_writers(&mut writers).await;
    assert!(s3lite_errkit::has(errs[0].as_ref().unwrap(), &SE::DiskNotFound), "a dropped writer is reported as not found");
    assert!(errs[2..].iter().all(Option::is_none));
    let expected = encoded_to_memory(&data).await;
    for index in 2..TOTAL {
        assert_eq!(*buffers[index].lock().unwrap(), *expected[index].lock().unwrap(), "shard {index}");
    }

    // one more failing writer than the quorum allows
    let (_, mut writers) = memory_writers(&[3, 4, 5]);
    writers[0] = Some(doomed_writer(&drives[0]));
    writers[1] = Some(doomed_writer(&drives[1]));
    let mut source = std::io::Cursor::new(data);
    let error = erasure().encode_value(&ctx(), &mut source, EncodeSink { writers: &mut writers, quorum: 4 }, &mut buffer).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &ErasureError::WriteQuorum), "{error:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn heal_rebuilds_the_lost_shards_byte_for_byte_and_reports_the_damage_it_met() {
    let data = payload(300);
    let expected = encoded_to_memory(&data).await;
    let mut behaviours = serving();
    behaviours[0] = Some(Behaviour::Fail(SE::FileNotFound));
    behaviours[5] = None;
    let shelf = Shelf::new(&shards_of(&data), &behaviours);
    let (buffers, mut writers) = memory_writers(&[0, 5]);
    let plan = ReadPlan { total_length: 300, prefer: &[] };
    let result = erasure().heal(&ctx(), &mut writers, shelf.readers.clone(), &plan).await;
    assert!(s3lite_errkit::has(&result.unwrap_err(), &SE::FileNotFound), "the damage is reported once every block is written");
    for index in [0, 5] {
        assert_eq!(*buffers[index].lock().unwrap(), *expected[index].lock().unwrap(), "rebuilt shard {index}");
    }
    assert!(writers[0].is_some() && writers[5].is_some(), "the caller gets its writers back");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn heal_of_an_intact_object_with_whole_blocks_writes_the_same_shards() {
    let data = payload(2 * BLOCK as usize);
    let expected = encoded_to_memory(&data).await;
    let shelf = Shelf::new(&shards_of(&data), &serving());
    let (buffers, mut writers) = memory_writers(&[1]);
    let plan = ReadPlan { total_length: data.len() as i64, prefer: &[false, true, false, false, false, false] };
    erasure().heal(&ctx(), &mut writers, shelf.readers.clone(), &plan).await.unwrap();
    assert_eq!(*buffers[1].lock().unwrap(), *expected[1].lock().unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn heal_without_enough_readers_or_without_writers_fails() {
    let data = payload(300);
    let mut behaviours = serving();
    for behaviour in &mut behaviours[..3] {
        *behaviour = Some(Behaviour::Fail(SE::DiskNotFound));
    }
    let shelf = Shelf::new(&shards_of(&data), &behaviours);
    let (_, mut writers) = memory_writers(&[0]);
    let plan = ReadPlan { total_length: 300, prefer: &[] };
    let error = erasure().heal(&ctx(), &mut writers, shelf.readers.clone(), &plan).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum), "{error:?}");
    assert!(writers[0].is_some(), "the writer is handed back");

    let shelf = Shelf::new(&shards_of(&data), &serving());
    let (_, mut no_writers) = memory_writers(&[]);
    let error = erasure().heal(&ctx(), &mut no_writers, shelf.readers.clone(), &plan).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &ErasureError::WriteQuorum), "nothing to write to: {error:?}");
    assert!(error.to_string().contains("offline-disks=6/6"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn heal_cannot_rebuild_from_shards_of_different_lengths() {
    let mut behaviours = serving();
    behaviours[0] = Some(Behaviour::ServeAtMost(8));
    let shelf = Shelf::new(&shards_of(&payload(300)), &behaviours);
    let (_, mut writers) = memory_writers(&[5]);
    let plan = ReadPlan { total_length: 300, prefer: &[] };
    let error = erasure().heal(&ctx(), &mut writers, shelf.readers.clone(), &plan).await.unwrap_err();
    assert!(error.to_string().contains("shard sizes do not match"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_empty_coder_cannot_encode_what_it_reads() {
    let mut writers: Vec<Option<ShardWriter>> = Vec::new();
    let mut source = std::io::Cursor::new(payload(10));
    let mut buffer = vec![0u8; BLOCK as usize];
    let error = Erasure::default().encode_value(&ctx(), &mut source, EncodeSink { writers: &mut writers, quorum: 0 }, &mut buffer).await.unwrap_err();
    assert!(error.to_string().contains("less than one data shard"), "{error}");
}
