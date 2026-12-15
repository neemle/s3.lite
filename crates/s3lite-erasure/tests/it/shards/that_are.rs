use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use s3lite_erasure::cmd::{
    DecodeRange, DecodeRequest, EncodeSink, Erasure, ReadPlan, ShardWriter, close_bitrot_writers, new_erasure,
    new_streaming_bitrot_writer_buffer,
};
use s3lite_types::domain::types::{ErasureError, RequestError};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use crate::shards::constants::{BLOCK, SHARD, TOTAL};
use crate::shards::behaviour::Behaviour;
use crate::shards::shelf::Shelf;
use crate::shards::failing_sink::FailingSink;
use crate::shards::memory_shards::MemoryShards;

pub(super) fn erasure() -> Erasure {
    new_erasure(&ctx(), 4, 2, BLOCK).unwrap()
}

pub(super) fn payload(n: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 11 + i / 5) % 253) as u8).collect()
}

/// The content of the six shard files of `data` without the bitrot hashes: every block of the object adds its slice to
/// each shard.
pub(super) fn shards_of(data: &[u8]) -> Vec<Vec<u8>> {
    let coder = erasure();
    let mut shards = vec![Vec::new(); TOTAL];
    for block in data.chunks(BLOCK as usize) {
        for (shard, slice) in shards.iter_mut().zip(coder.encode_data(&ctx(), block).unwrap()) {
            shard.extend(slice);
        }
    }
    shards
}

pub(super) fn serving() -> Vec<Option<Behaviour>> {
    vec![Some(Behaviour::Serve); TOTAL]
}

/// Decodes `[offset, offset + length)` of an object of `total` bytes into memory.
async fn decode(shelf: &Shelf, window: (i64, i64), total: i64, prefer: &[bool]) -> (Vec<u8>, i64, Option<anyhow::Error>) {
    let mut out = Vec::new();
    let request = DecodeRequest { range: DecodeRange { offset: window.0, length: window.1 }, plan: ReadPlan { total_length: total, prefer } };
    let (written, error) = erasure().decode_value(&ctx(), &mut out, shelf.readers.clone(), &request).await;
    (out, written, error)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_missing_shard_file_is_reported_together_with_the_data_and_wins_over_a_corrupt_one() {
    let data = payload(300);
    let mut behaviours = serving();
    behaviours[0] = Some(Behaviour::Fail(SE::FileCorrupt));
    behaviours[1] = Some(Behaviour::Fail(SE::FileNotFound));
    let shelf = Shelf::new(&shards_of(&data), &behaviours);
    let (out, written, error) = decode(&shelf, (0, 300), 300, &[]).await;
    assert_eq!((out, written), (data, 300));
    assert!(s3lite_errkit::has(&error.expect("the caller is told to heal"), &SE::FileNotFound));
    assert_eq!(shelf.closes[0].load(Ordering::SeqCst), 1, "a reader that failed is closed once and not asked again");
    assert_eq!(shelf.reads()[0], 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_corrupt_shard_alone_is_reported_as_corrupt() {
    let data = payload(300);
    let mut behaviours = serving();
    behaviours[2] = Some(Behaviour::Fail(SE::FileCorrupt));
    let shelf = Shelf::new(&shards_of(&data), &behaviours);
    let (out, _, error) = decode(&shelf, (0, 300), 300, &[]).await;
    assert_eq!(out, data);
    assert!(s3lite_errkit::has(&error.unwrap(), &SE::FileCorrupt));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lost_drives_and_unexpected_failures_do_not_ask_for_a_heal() {
    let data = payload(300);
    let mut behaviours = serving();
    behaviours[0] = Some(Behaviour::Fail(SE::DiskNotFound));
    behaviours[1] = Some(Behaviour::Fail(SE::FaultyDisk));
    let shelf = Shelf::new(&shards_of(&data), &behaviours);
    let (out, written, error) = decode(&shelf, (0, 300), 300, &[]).await;
    assert_eq!((out, written), (data, 300));
    assert!(error.is_none(), "{error:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn too_few_shards_is_a_read_quorum_error_that_counts_the_offline_drives() {
    let mut behaviours = serving();
    for behaviour in &mut behaviours[..3] {
        *behaviour = Some(Behaviour::Fail(SE::DiskNotFound));
    }
    let shelf = Shelf::new(&shards_of(&payload(300)), &behaviours);
    let (out, written, error) = decode(&shelf, (0, 300), 300, &[]).await;
    assert!(out.is_empty());
    assert_eq!(written, -1);
    let error = error.expect("below the read quorum");
    assert!(error.to_string().contains("offline-disks=3/6"), "{error}");
    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum), "the sentinel stays reachable: {error:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn drives_that_are_not_there_are_skipped_without_counting_as_offline() {
    let data = payload(200);
    let mut behaviours = serving();
    behaviours[0] = None;
    behaviours[3] = None;
    let shelf = Shelf::new(&shards_of(&data), &behaviours);
    let (out, _, error) = decode(&shelf, (0, 200), 200, &[]).await;
    assert_eq!(out, data);
    assert!(error.is_none());
    behaviours[1] = None;
    let shelf = Shelf::new(&shards_of(&data), &behaviours);
    let (_, _, error) = decode(&shelf, (0, 200), 200, &[]).await;
    assert!(error.unwrap().to_string().contains("offline-disks=0/6"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn preferred_readers_are_read_first() {
    let data = payload(300); // three blocks
    let cases: Vec<(&str, Vec<bool>, Vec<Option<Behaviour>>, Vec<usize>)> = vec![
        ("the last four", vec![false, false, true, true, true, true], serving(), vec![0, 0, 3, 3, 3, 3]),
        ("the first four stay in place", vec![true, true, true, true, false, false], serving(), vec![3, 3, 3, 3, 0, 0]),
        (
            "a preferred drive that is not there is skipped",
            vec![true, false, false, true, true, true],
            {
                let mut behaviours = serving();
                behaviours[3] = None;
                behaviours
            },
            vec![3, 3, 0, 0, 3, 3],
        ),
        ("a preference of the wrong length is ignored", vec![false, false, true], serving(), vec![3, 3, 3, 3, 0, 0]),
    ];
    for (name, prefer, behaviours, want) in cases {
        let shelf = Shelf::new(&shards_of(&data), &behaviours);
        let (out, _, error) = decode(&shelf, (0, 300), 300, &prefer).await;
        assert_eq!(out, data, "{name}");
        assert!(error.is_none(), "{name}: {error:?}");
        assert_eq!(shelf.reads(), want, "{name}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn short_reads_are_completed_and_a_shard_that_ends_early_fails_the_read() {
    // a reader that serves half a shard per call is read again until the shard is full (io.ReadFull of the reference)
    let data = payload(300);
    let behaviours = vec![Some(Behaviour::ServeAtMost(SHARD / 2)); TOTAL];
    let shelf = Shelf::new(&shards_of(&data), &behaviours);
    let (out, written, error) = decode(&shelf, (0, 128), 300, &[]).await;
    assert_eq!((out, written), (data[..128].to_vec(), 128));
    assert!(error.is_none(), "{error:?}");
    let (out, written, error) = decode(&shelf, (100, 20), 300, &[]).await;
    assert_eq!((out, written), (data[100..120].to_vec(), 20));
    assert!(error.is_none(), "{error:?}");

    // every shard file ends after the first block: the second block cannot be read from any drive
    let mut truncated = shards_of(&data);
    for shard in &mut truncated {
        shard.truncate(SHARD);
    }
    let shelf = Shelf::new(&truncated, &serving());
    let (out, written, error) = decode(&shelf, (0, 300), 300, &[]).await;
    assert_eq!((out, written), (data[..128].to_vec(), -1), "the first block was delivered");
    assert!(s3lite_errkit::has(&error.unwrap(), &ErasureError::ReadQuorum));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_truncated_shard_and_a_missing_one_are_rebuilt_from_the_parity_and_reported() {
    let data = payload(128);
    let mut shards = shards_of(&data);
    shards[0].truncate(8);
    let mut behaviours = serving();
    behaviours[3] = Some(Behaviour::Fail(SE::FileNotFound));
    let shelf = Shelf::new(&shards, &behaviours);
    let (out, written, error) = decode(&shelf, (0, 128), 128, &[]).await;
    assert_eq!((out, written), (data, 128));
    assert!(s3lite_errkit::has(&error.expect("the caller is told to heal"), &SE::FileNotFound), "a missing shard file wins over a corrupt one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ranges_outside_the_object_are_refused_and_an_empty_range_reads_nothing() {
    let shelf = Shelf::new(&shards_of(&payload(100)), &serving());
    for (offset, length) in [(-1i64, 1i64), (0, -1), (50, 60)] {
        let (out, written, error) = decode(&shelf, (offset, length), 100, &[]).await;
        assert!(out.is_empty());
        assert_eq!(written, -1, "window {offset}+{length}");
        assert!(s3lite_errkit::has(&error.unwrap(), &RequestError::InvalidArgument), "window {offset}+{length}");
    }
    let (out, written, error) = decode(&shelf, (100, 0), 100, &[]).await;
    assert!((out.is_empty(), written, error.is_none()) == (true, 0, true));
    assert_eq!(shelf.reads(), vec![0; TOTAL], "no drive was touched");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sink_that_fails_stops_the_decode() {
    let shelf = Shelf::new(&shards_of(&payload(300)), &serving());
    let request = DecodeRequest { range: DecodeRange { offset: 0, length: 300 }, plan: ReadPlan { total_length: 300, prefer: &[] } };
    let (written, error) = erasure().decode_value(&ctx(), &mut FailingSink, shelf.readers.clone(), &request).await;
    assert_eq!(written, -1);
    assert!(error.unwrap().to_string().contains("sink is gone"));
}

// io.Writer contract: a bounded pipe (the ILM transition and replication pipes) takes fewer bytes than offered per
// AsyncWrite::write; the block writer must keep going until all of the window is written (live smoke: every ILM transition
// failed with LessData because a short write was counted as the whole block).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bounded_pipe_that_takes_a_few_bytes_at_a_time_receives_the_whole_window() {
    use tokio::io::AsyncReadExt;
    let data = payload(1000);
    let shelf = Shelf::new(&shards_of(&data), &serving());
    let (mut sender, mut receiver) = tokio::io::duplex(7);
    let reader = tokio::spawn(async move {
        let mut got = Vec::new();
        receiver.read_to_end(&mut got).await.unwrap();
        got
    });
    let request = DecodeRequest { range: DecodeRange { offset: 100, length: 700 }, plan: ReadPlan { total_length: 1000, prefer: &[] } };
    let (written, error) = erasure().decode_value(&ctx(), &mut sender, shelf.readers.clone(), &request).await;
    drop(sender);
    assert!(error.is_none(), "{error:?}");
    assert_eq!(written, 700);
    assert!(reader.await.unwrap() == data[100..800], "the pipe saw exactly the window");
}

pub(super) fn memory_writers(present: &[usize]) -> (MemoryShards, Vec<Option<ShardWriter>>) {
    let buffers: MemoryShards = (0..TOTAL).map(|_| Arc::default()).collect();
    let writers = (0..TOTAL)
        .map(|index| present.contains(&index).then(|| new_streaming_bitrot_writer_buffer(buffers[index].clone(), SHARD as i64)))
        .collect();
    (buffers, writers)
}

/// The shard files `data` encodes to, hashes included.
pub(super) async fn encoded_to_memory(data: &[u8]) -> MemoryShards {
    let (buffers, mut writers) = memory_writers(&[0, 1, 2, 3, 4, 5]);
    let mut source = std::io::Cursor::new(data.to_vec());
    let mut buffer = vec![0u8; BLOCK as usize];
    let written = erasure().encode_value(&ctx(), &mut source, EncodeSink { writers: &mut writers, quorum: 5 }, &mut buffer).await.unwrap();
    assert_eq!(written, data.len() as i64);
    close_bitrot_writers(&mut writers).await;
    buffers
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_of_whole_blocks_ends_at_the_block_boundary() {
    let buffers = encoded_to_memory(&payload(2 * BLOCK as usize)).await;
    for buffer in &buffers {
        assert_eq!(buffer.lock().unwrap().len(), 2 * (32 + SHARD), "two blocks, no empty third one");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn encode_and_heal_refuse_a_wrong_number_of_writers() {
    let (_, mut writers) = memory_writers(&[0, 1, 2, 3, 4]);
    writers.pop();
    let mut source = std::io::Cursor::new(payload(10));
    let mut buffer = vec![0u8; BLOCK as usize];
    let error = erasure().encode_value(&ctx(), &mut source, EncodeSink { writers: &mut writers, quorum: 4 }, &mut buffer).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    assert_eq!(writers.len(), 5, "the caller keeps its writers");
    let shelf = Shelf::new(&shards_of(&payload(10)), &serving());
    let plan = ReadPlan { total_length: 10, prefer: &[] };
    let error = erasure().heal(&ctx(), &mut writers, shelf.readers.clone(), &plan).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    assert_eq!(shelf.reads(), vec![0; TOTAL]);
}
