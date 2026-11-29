use crate::it_tests::common::*;
use s3lite_types::cmd::StorageError as SE;
use crate::cmd::{EncodeSink, Erasure, ReadPlan, ShardWriter};
use s3lite_types::domain::types::ErasureError;
use crate::it_tests::shards::constants::{BLOCK, TOTAL};
use crate::it_tests::shards::that_are::{encoded_to_memory, erasure, memory_writers, payload, serving, shards_of};
use crate::it_tests::shards::behaviour::Behaviour;
use crate::it_tests::shards::shelf::Shelf;
use crate::it_tests::shards::failing_source::FailingSource;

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
