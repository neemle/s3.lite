//! Bitrot protection: streaming (HighwayHash256S) and whole-file (SHA256) writers and readers over real drives, hash
//! verification on read, the writer contract (chunk sizes, finished streams) and the start-up self tests.
use crate::common::*;
use s3lite_erasure::cmd::{
    bitrot_self_test, close_bitrot_readers, close_bitrot_writers, erasure_self_test, new_bitrot_reader, new_bitrot_writer,
    new_streaming_bitrot_writer_buffer, ShardFileSpec, ShardReadSpec, ShardWriter,
};
use s3lite_types::cmd::StorageError as SE;
use s3lite_stored_model::WholeFileDigest;
use s3lite_types::reloc::erasure::{HIGHWAY_HASH256_S, SHA256};
use s3lite_v1_shards::whole_file_sum;

const BUCKET: &str = "bucket";
const FILE: &str = "obj/part.1";
const SHARD: i64 = 64;

/// The bytes of a shard file: the data and the 32 bytes of the hash in front of every shard.
fn framed_length(size: i64, shard_size: i64) -> i64 {
    size + (size + shard_size - 1) / shard_size * 32
}

async fn drive() -> Drive {
    let test_drive = open_drive("bitrot", 0);
    test_drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    test_drive
}

fn payload(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 13 + 5) as u8).collect()
}

/// Writes `data` as consecutive shard-sized chunks through a streaming bitrot writer and closes it.
async fn write_streaming(drive: &Drive, data: &[u8]) {
    let len = data.len() as i64;
    let mut w = new_bitrot_writer(drive.api(), &ShardFileSpec { origvolume: BUCKET, volume: BUCKET, file_path: FILE, length: len, shard_size: SHARD }, shard_io());
    for chunk in data.chunks(SHARD as usize) {
        w.write(chunk).await.unwrap();
    }
    let mut ws = vec![Some(w)];
    let errs = close_bitrot_writers(&mut ws).await;
    assert!(errs[0].is_none(), "close: {:?}", errs[0]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn streaming_files_carry_one_hash_per_shard_block_and_read_back() {
    let test_drive = drive().await;
    let data = payload(SHARD as usize * 2 + 10);
    write_streaming(&test_drive, &data).await;

    let on_disk = std::fs::read(test_drive.path("bucket/obj/part.1")).unwrap();
    assert_eq!(
        on_disk.len() as i64,
        framed_length(data.len() as i64, SHARD)
    );
    assert_eq!(
        on_disk.len(),
        data.len() + 3 * 32,
        "3 blocks, one 32-byte HighwayHash256 each"
    );

    let mut bitrot_reader = new_bitrot_reader(test_drive.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: FILE, till_offset: data.len() as i64, algo: HIGHWAY_HASH256_S, shard_size: SHARD }, Vec::new());
    let mut got = Vec::new();
    for (i, chunk) in data.chunks(SHARD as usize).enumerate() {
        let mut buffer = vec![0u8; chunk.len()];
        let n = bitrot_reader.read_at(&mut buffer, i as i64 * SHARD).await.unwrap();
        assert_eq!(n, chunk.len());
        got.extend_from_slice(&buffer);
    }
    assert_eq!(got, data);
    close_bitrot_readers(&mut [Some(bitrot_reader)]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_flipped_byte_is_reported_as_file_corrupt_in_its_block_only() {
    let test_drive = drive().await;
    let data = payload(SHARD as usize * 3);
    write_streaming(&test_drive, &data).await;

    let path = test_drive.path("bucket/obj/part.1");
    let mut raw = std::fs::read(&path).unwrap();
    let second_block_data = (32 + SHARD as usize) + 32 + 5; // inside the data of block 1
    raw[second_block_data] ^= 0x40;
    std::fs::write(&path, raw).unwrap();

    let mut bitrot_reader = new_bitrot_reader(test_drive.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: FILE, till_offset: data.len() as i64, algo: HIGHWAY_HASH256_S, shard_size: SHARD }, Vec::new());
    let mut buffer = vec![0u8; SHARD as usize];
    bitrot_reader.read_at(&mut buffer, 0).await.expect("block 0 is intact");
    let error = bitrot_reader.read_at(&mut buffer, SHARD).await.expect_err("block 1 is corrupt");
    assert!(s3lite_errkit::has(&error, &SE::FileCorrupt), "{error:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_flipped_hash_byte_is_detected_too() {
    let test_drive = drive().await;
    let data = payload(SHARD as usize);
    write_streaming(&test_drive, &data).await;
    let path = test_drive.path("bucket/obj/part.1");
    let mut raw = std::fs::read(&path).unwrap();
    raw[3] ^= 1; // inside the stored hash
    std::fs::write(&path, raw).unwrap();
    let mut bitrot_reader = new_bitrot_reader(test_drive.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: FILE, till_offset: data.len() as i64, algo: HIGHWAY_HASH256_S, shard_size: SHARD }, Vec::new());
    let mut buffer = vec![0u8; SHARD as usize];
    assert!(s3lite_errkit::has(
        &bitrot_reader.read_at(&mut buffer, 0).await.unwrap_err(),
        &SE::FileCorrupt
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unaligned_or_out_of_order_reads_are_refused() {
    let test_drive = drive().await;
    let data = payload(SHARD as usize * 2);
    write_streaming(&test_drive, &data).await;
    let mut bitrot_reader = new_bitrot_reader(test_drive.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: FILE, till_offset: data.len() as i64, algo: HIGHWAY_HASH256_S, shard_size: SHARD }, Vec::new());
    let mut buffer = vec![0u8; SHARD as usize];
    assert!(
        s3lite_errkit::has(&bitrot_reader.read_at(&mut buffer, 7).await.unwrap_err(), &SE::Unexpected),
        "unaligned offset"
    );
    bitrot_reader.read_at(&mut buffer, 0).await.unwrap();
    assert!(
        s3lite_errkit::has(&bitrot_reader.read_at(&mut buffer, 0).await.unwrap_err(), &SE::Unexpected),
        "re-reading block 0"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_missing_file_is_an_error_not_a_panic() {
    let test_drive = drive().await;
    let mut bitrot_reader = new_bitrot_reader(test_drive.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: "obj/none", till_offset: 128, algo: HIGHWAY_HASH256_S, shard_size: SHARD }, Vec::new());
    let mut buffer = vec![0u8; SHARD as usize];
    assert!(bitrot_reader.read_at(&mut buffer, 0).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn inline_data_is_read_without_touching_the_drive() {
    let test_drive = drive().await;
    let data = payload(SHARD as usize + 3);
    write_streaming(&test_drive, &data).await;
    let inline = std::fs::read(test_drive.path("bucket/obj/part.1")).unwrap();
    std::fs::remove_file(test_drive.path("bucket/obj/part.1")).unwrap();
    let mut bitrot_reader = new_bitrot_reader(test_drive.api(), inline, &ShardReadSpec { volume: BUCKET, file_path: FILE, till_offset: data.len() as i64, algo: HIGHWAY_HASH256_S, shard_size: SHARD }, Vec::new());
    let mut buffer = vec![0u8; SHARD as usize];
    bitrot_reader.read_at(&mut buffer, 0).await.unwrap();
    assert_eq!(buffer, &data[..SHARD as usize]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_may_follow_the_short_tail_of_a_shard_stream() {
    let memory = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut w = new_streaming_bitrot_writer_buffer(memory.clone(), SHARD);
    w.write(&[]).await.expect("an empty write is a no-op");
    w.write(&payload(SHARD as usize)).await.unwrap();
    w.write(&payload(4)).await.unwrap(); // the short tail finishes the stream
    assert!(w.write(&payload(1)).await.is_err(), "nothing may follow the short tail");
    assert_eq!(memory.lock().unwrap().len() as i64, framed_length(SHARD + 4, SHARD), "the two accepted blocks");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_chunk_breaks_the_stream_of_a_drive_writer() {
    let test_drive = drive().await;
    let spec = ShardFileSpec { origvolume: BUCKET, volume: BUCKET, file_path: FILE, length: 2 * SHARD, shard_size: SHARD };
    let mut w = new_bitrot_writer(test_drive.api(), &spec, shard_io());
    w.write(&payload(SHARD as usize)).await.unwrap();
    assert!(w.write(&payload(SHARD as usize + 1)).await.is_err(), "larger than the shard size");
    assert!(w.write(&payload(SHARD as usize)).await.is_err(), "the drive was told that the stream is broken");
    let _ = close_bitrot_writers(&mut [Some(w)]).await;
}

/// A writer that is dropped before it was closed (an encode that was cancelled) ends the stream of its drive writer: the task that
/// feeds the drive would otherwise wait for bytes for good and keep a thread of the runtime, so that the runtime could not stop.
#[test]
fn a_writer_dropped_before_it_was_closed_releases_the_task_that_feeds_the_drive() {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    runtime.block_on(async {
        let test_drive = drive().await;
        let spec = ShardFileSpec { origvolume: BUCKET, volume: BUCKET, file_path: FILE, length: 2 * SHARD, shard_size: SHARD };
        let mut w = new_bitrot_writer(test_drive.api(), &spec, shard_io());
        w.write(&payload(SHARD as usize)).await.unwrap();
        drop(w);
        // the drive writer takes the broken stream and ends
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    });
    let started = std::time::Instant::now();
    runtime.shutdown_timeout(std::time::Duration::from_secs(20));
    assert!(started.elapsed() < std::time::Duration::from_secs(10), "the runtime waited for a drive writer that nobody feeds");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_memory_writer_keeps_only_the_blocks_it_accepted() {
    let memory = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut w = new_streaming_bitrot_writer_buffer(memory.clone(), SHARD);
    w.write(&payload(SHARD as usize)).await.unwrap();
    assert!(w.write(&payload(SHARD as usize + 1)).await.is_err(), "larger than the shard size");
    assert_eq!(memory.lock().unwrap().len(), 32 + SHARD as usize, "one hash and one block");
    let errs = close_bitrot_writers(&mut [Some(w)]).await;
    assert!(errs[0].is_none(), "closing a memory writer never fails");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_writer_of_unknown_length_creates_the_file_of_the_blocks_it_got() {
    let test_drive = drive().await;
    let spec = ShardFileSpec { origvolume: BUCKET, volume: BUCKET, file_path: FILE, length: -1, shard_size: SHARD };
    let mut w = new_bitrot_writer(test_drive.api(), &spec, shard_io());
    w.write(&payload(SHARD as usize)).await.unwrap();
    w.write(&payload(7)).await.unwrap();
    let errs = close_bitrot_writers(&mut [Some(w)]).await;
    assert!(errs[0].is_none());
    assert_eq!(std::fs::metadata(test_drive.path("bucket/obj/part.1")).unwrap().len() as usize, 2 * 32 + SHARD as usize + 7);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_empty_range_has_no_block_to_read() {
    let test_drive = drive().await;
    let mut bitrot_reader = new_bitrot_reader(test_drive.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: "obj/none", till_offset: 0, algo: HIGHWAY_HASH256_S, shard_size: SHARD }, Vec::new());
    let mut buffer = vec![0u8; 4];
    let error = bitrot_reader.read_at(&mut buffer, 0).await.unwrap_err();
    assert!(error.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() == std::io::ErrorKind::UnexpectedEof), "{error:?}");
}

/// The plain file and the SHA256 sum an older server recorded in xl.meta for it.
async fn write_whole_file(drive: &Drive, data: &[u8]) -> Vec<u8> {
    drive.api().write_all(&ctx(), BUCKET.to_string(), FILE.to_string(), data.to_vec()).await.unwrap();
    whole_file_sum(WholeFileDigest::Sha256, data)
}

fn whole_reader(drive: &Drive, till_offset: i64, sum: Vec<u8>) -> Box<dyn s3lite_erasure::cmd::ReadAt> {
    new_bitrot_reader(drive.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: FILE, till_offset, algo: SHA256, shard_size: SHARD }, sum)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn whole_file_bitrot_verifies_against_the_recorded_sum_and_serves_the_file_in_pieces() {
    let test_drive = drive().await;
    let data = payload(200);
    let sum = write_whole_file(&test_drive, &data).await;

    let mut read_at = whole_reader(&test_drive, data.len() as i64, sum.clone());
    let mut first = vec![0u8; 120];
    let mut second = vec![0u8; 80];
    assert_eq!(read_at.read_at(&mut first, 0).await.unwrap(), 120);
    assert_eq!(read_at.read_at(&mut second, 120).await.unwrap(), 80, "the verified bytes are served in pieces");
    assert_eq!([first, second].concat(), data);
    let mut more = vec![0u8; 1];
    assert!(s3lite_errkit::has(&read_at.read_at(&mut more, 200).await.unwrap_err(), &SE::LessData), "nothing is left");

    // closing drops the verified bytes: the next read verifies the file again
    read_at.close().await;
    let mut again = vec![0u8; 200];
    assert_eq!(read_at.read_at(&mut again, 0).await.unwrap(), 200);
    assert_eq!(again, data);

    let mut wrong = sum;
    wrong[0] ^= 0xff;
    let mut read_at = whole_reader(&test_drive, data.len() as i64, wrong);
    assert!(s3lite_errkit::has(&read_at.read_at(&mut again, 0).await.unwrap_err(), &SE::FileCorrupt));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_whole_file_read_beyond_the_requested_range_is_an_error() {
    let test_drive = drive().await;
    let data = payload(64);
    let sum = write_whole_file(&test_drive, &data).await;
    let mut read_at = whole_reader(&test_drive, 64, sum);
    let mut buffer = vec![0u8; 8];
    assert!(read_at.read_at(&mut buffer, 128).await.is_err(), "the offset is past the end of the range");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn closing_a_missing_writer_reports_disk_not_found() {
    let mut ws: Vec<Option<ShardWriter>> = vec![None];
    let errs = close_bitrot_writers(&mut ws).await;
    assert!(s3lite_errkit::has(errs[0].as_ref().unwrap(), &SE::DiskNotFound));
}

#[test]
fn the_start_up_self_tests_pass() {
    bitrot_self_test().unwrap();
    erasure_self_test().unwrap();
}
