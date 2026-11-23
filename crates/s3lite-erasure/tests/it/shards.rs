//! The shard pipeline against readers, writers, sources and sinks that fail on cue: which damage a decode reports so that
//! the caller heals, how the read quorum failure counts the offline drives, which readers are tried first, short and
//! inconsistent shards, and the failures of encode and heal.
use crate::common::{Drive, ctx, open_drives};
use s3lite_erasure::cmd::{
    close_bitrot_writers, new_bitrot_writer, new_erasure, new_streaming_bitrot_writer_buffer, DecodeRange, DecodeRequest, EncodeSink, Erasure,
    ReadAt, ReadPlan, ReaderAtShared, ShardFileSpec, ShardIo, ShardWriter,
};
use s3lite_types::cmd::StorageError as SE;
use s3lite_types::domain::types::{ErasureError, RequestError};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

const BLOCK: i64 = 128;
const SHARD: usize = 32;
const TOTAL: usize = 6;

fn erasure() -> Erasure {
    new_erasure(&ctx(), 4, 2, BLOCK).unwrap()
}

fn payload(n: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 11 + i / 5) % 253) as u8).collect()
}

/// The content of the six shard files of `data` without the bitrot hashes: every block of the object adds its slice to
/// each shard.
fn shards_of(data: &[u8]) -> Vec<Vec<u8>> {
    let coder = erasure();
    let mut shards = vec![Vec::new(); TOTAL];
    for block in data.chunks(BLOCK as usize) {
        for (shard, slice) in shards.iter_mut().zip(coder.encode_data(&ctx(), block).unwrap()) {
            shard.extend(slice);
        }
    }
    shards
}

/// What a scripted shard reader does when it is asked.
#[derive(Clone, Copy)]
enum Behaviour {
    Serve,
    ServeAtMost(usize),
    Fail(SE),
}

struct Scripted {
    shard: Vec<u8>,
    behaviour: Behaviour,
    reads: Arc<AtomicUsize>,
    closes: Arc<AtomicUsize>,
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

/// Six scripted readers (`None` where the drive is not there) and the number of reads and closes each one saw.
struct Shelf {
    readers: Vec<Option<ReaderAtShared>>,
    reads: Vec<Arc<AtomicUsize>>,
    closes: Vec<Arc<AtomicUsize>>,
}

impl Shelf {
    fn new(shards: &[Vec<u8>], behaviours: &[Option<Behaviour>]) -> Shelf {
        let reads: Vec<Arc<AtomicUsize>> = (0..TOTAL).map(|_| Arc::default()).collect();
        let closes: Vec<Arc<AtomicUsize>> = (0..TOTAL).map(|_| Arc::default()).collect();
        let readers = behaviours
            .iter()
            .enumerate()
            .map(|(index, behaviour)| {
                behaviour.map(|behaviour| {
                    let scripted = Scripted { shard: shards[index].clone(), behaviour, reads: reads[index].clone(), closes: closes[index].clone() };
                    Arc::new(tokio::sync::Mutex::new(Box::new(scripted) as Box<dyn ReadAt>))
                })
            })
            .collect();
        Shelf { readers, reads, closes }
    }

    fn reads(&self) -> Vec<usize> {
        self.reads.iter().map(|count| count.load(Ordering::SeqCst)).collect()
    }
}

fn serving() -> Vec<Option<Behaviour>> {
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
async fn short_reads_cannot_fill_the_requested_range() {
    let data = payload(300);
    let behaviours = vec![Some(Behaviour::ServeAtMost(SHARD / 2)); TOTAL];
    let shelf = Shelf::new(&shards_of(&data), &behaviours);
    let (_, written, error) = decode(&shelf, (0, 128), 300, &[]).await;
    assert_eq!(written, -1);
    assert!(error.unwrap().to_string().contains("not enough data"), "four half shards are 64 of the 128 bytes");

    // enough data for the length but the offset skips all of it: less was written than asked
    let (out, written, error) = decode(&shelf, (100, 20), 300, &[]).await;
    assert!(out.is_empty());
    assert_eq!(written, 0);
    assert!(s3lite_errkit::has(&error.unwrap(), &SE::LessData));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn shards_of_different_lengths_cannot_be_reconstructed() {
    let data = payload(128);
    let mut behaviours = serving();
    behaviours[0] = Some(Behaviour::ServeAtMost(8));
    behaviours[3] = Some(Behaviour::Fail(SE::FileNotFound));
    let shelf = Shelf::new(&shards_of(&data), &behaviours);
    let (out, written, error) = decode(&shelf, (0, 128), 128, &[]).await;
    assert!(out.is_empty());
    assert_eq!(written, -1);
    assert!(error.unwrap().to_string().contains("shard sizes do not match"));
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

struct FailingSink;

impl tokio::io::AsyncWrite for FailingSink {
    fn poll_write(self: Pin<&mut Self>, _cx: &mut Context<'_>, _buffer: &[u8]) -> Poll<std::io::Result<usize>> {
        Poll::Ready(Err(std::io::Error::other("sink is gone")))
    }
    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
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

type MemoryShards = Vec<Arc<Mutex<Vec<u8>>>>;

fn memory_writers(present: &[usize]) -> (MemoryShards, Vec<Option<ShardWriter>>) {
    let buffers: MemoryShards = (0..TOTAL).map(|_| Arc::default()).collect();
    let writers = (0..TOTAL)
        .map(|index| present.contains(&index).then(|| new_streaming_bitrot_writer_buffer(buffers[index].clone(), SHARD as i64)))
        .collect();
    (buffers, writers)
}

/// The shard files `data` encodes to, hashes included.
async fn encoded_to_memory(data: &[u8]) -> MemoryShards {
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

struct FailingSource;

impl tokio::io::AsyncRead for FailingSource {
    fn poll_read(self: Pin<&mut Self>, _cx: &mut Context<'_>, _buffer: &mut tokio::io::ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(std::io::Error::other("source is gone")))
    }
}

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
