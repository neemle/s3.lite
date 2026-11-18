//! Bitrot protection: streaming (HighwayHash256S) and whole-file (SHA256) writers and readers over real drives, hash
//! verification on read, the writer contract (chunk sizes, finished streams) and the start-up self tests.
use crate::common::*;
use s3lite_erasure::cmd::{
    bitrot_self_test, bitrot_writer_sum, close_bitrot_readers, close_bitrot_writers, erasure_self_test, new_bitrot_reader,
    new_bitrot_writer, ShardFileSpec, ShardReadSpec, ShardWriter,
};
use s3lite_types::cmd::StorageError as SE;
use s3lite_types::reloc::erasure::{bitrot_shard_file_size, HIGHWAY_HASH256_S, SHA256};

const BUCKET: &str = "bucket";
const FILE: &str = "obj/part.1";
const SHARD: i64 = 64;

async fn drive() -> Drive {
    let d = open_drive("bitrot", 0);
    d.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    d
}

fn payload(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 13 + 5) as u8).collect()
}

/// Writes `data` as consecutive shard-sized chunks through a streaming bitrot writer and closes it.
async fn write_streaming(d: &Drive, data: &[u8]) {
    let len = data.len() as i64;
    let mut w = new_bitrot_writer(d.api(), &ShardFileSpec { origvolume: BUCKET, volume: BUCKET, file_path: FILE, length: len, algo: HIGHWAY_HASH256_S, shard_size: SHARD }, shard_io());
    for chunk in data.chunks(SHARD as usize) {
        w.write(chunk).await.unwrap();
    }
    let mut ws = vec![Some(w)];
    let errs = close_bitrot_writers(&mut ws).await;
    assert!(errs[0].is_none(), "close: {:?}", errs[0]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn streaming_files_carry_one_hash_per_shard_block_and_read_back() {
    let d = drive().await;
    let data = payload(SHARD as usize * 2 + 10);
    write_streaming(&d, &data).await;

    let on_disk = std::fs::read(d.path("bucket/obj/part.1")).unwrap();
    assert_eq!(
        on_disk.len() as i64,
        bitrot_shard_file_size(data.len() as i64, SHARD, HIGHWAY_HASH256_S)
    );
    assert_eq!(
        on_disk.len(),
        data.len() + 3 * 32,
        "3 blocks, one 32-byte HighwayHash256 each"
    );

    let mut r = new_bitrot_reader(d.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: FILE, till_offset: data.len() as i64, algo: HIGHWAY_HASH256_S, shard_size: SHARD }, Vec::new());
    let mut got = Vec::new();
    for (i, chunk) in data.chunks(SHARD as usize).enumerate() {
        let mut buffer = vec![0u8; chunk.len()];
        let n = r.read_at(&mut buffer, i as i64 * SHARD).await.unwrap();
        assert_eq!(n, chunk.len());
        got.extend_from_slice(&buffer);
    }
    assert_eq!(got, data);
    close_bitrot_readers(&mut [Some(r)]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_flipped_byte_is_reported_as_file_corrupt_in_its_block_only() {
    let d = drive().await;
    let data = payload(SHARD as usize * 3);
    write_streaming(&d, &data).await;

    let path = d.path("bucket/obj/part.1");
    let mut raw = std::fs::read(&path).unwrap();
    let second_block_data = (32 + SHARD as usize) + 32 + 5; // inside the data of block 1
    raw[second_block_data] ^= 0x40;
    std::fs::write(&path, raw).unwrap();

    let mut r = new_bitrot_reader(d.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: FILE, till_offset: data.len() as i64, algo: HIGHWAY_HASH256_S, shard_size: SHARD }, Vec::new());
    let mut buffer = vec![0u8; SHARD as usize];
    r.read_at(&mut buffer, 0).await.expect("block 0 is intact");
    let error = r.read_at(&mut buffer, SHARD).await.expect_err("block 1 is corrupt");
    assert!(s3lite_errkit::has(&error, &SE::FileCorrupt), "{error:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_flipped_hash_byte_is_detected_too() {
    let d = drive().await;
    let data = payload(SHARD as usize);
    write_streaming(&d, &data).await;
    let path = d.path("bucket/obj/part.1");
    let mut raw = std::fs::read(&path).unwrap();
    raw[3] ^= 1; // inside the stored hash
    std::fs::write(&path, raw).unwrap();
    let mut r = new_bitrot_reader(d.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: FILE, till_offset: data.len() as i64, algo: HIGHWAY_HASH256_S, shard_size: SHARD }, Vec::new());
    let mut buffer = vec![0u8; SHARD as usize];
    assert!(s3lite_errkit::has(
        &r.read_at(&mut buffer, 0).await.unwrap_err(),
        &SE::FileCorrupt
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unaligned_or_out_of_order_reads_are_refused() {
    let d = drive().await;
    let data = payload(SHARD as usize * 2);
    write_streaming(&d, &data).await;
    let mut r = new_bitrot_reader(d.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: FILE, till_offset: data.len() as i64, algo: HIGHWAY_HASH256_S, shard_size: SHARD }, Vec::new());
    let mut buffer = vec![0u8; SHARD as usize];
    assert!(
        s3lite_errkit::has(&r.read_at(&mut buffer, 7).await.unwrap_err(), &SE::Unexpected),
        "unaligned offset"
    );
    r.read_at(&mut buffer, 0).await.unwrap();
    assert!(
        s3lite_errkit::has(&r.read_at(&mut buffer, 0).await.unwrap_err(), &SE::Unexpected),
        "re-reading block 0"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_missing_file_is_an_error_not_a_panic() {
    let d = drive().await;
    let mut r = new_bitrot_reader(d.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: "obj/none", till_offset: 128, algo: HIGHWAY_HASH256_S, shard_size: SHARD }, Vec::new());
    let mut buffer = vec![0u8; SHARD as usize];
    assert!(r.read_at(&mut buffer, 0).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn inline_data_is_read_without_touching_the_drive() {
    let d = drive().await;
    let data = payload(SHARD as usize + 3);
    write_streaming(&d, &data).await;
    let inline = std::fs::read(d.path("bucket/obj/part.1")).unwrap();
    std::fs::remove_file(d.path("bucket/obj/part.1")).unwrap();
    let mut r = new_bitrot_reader(d.api(), inline, &ShardReadSpec { volume: BUCKET, file_path: FILE, till_offset: data.len() as i64, algo: HIGHWAY_HASH256_S, shard_size: SHARD }, Vec::new());
    let mut buffer = vec![0u8; SHARD as usize];
    r.read_at(&mut buffer, 0).await.unwrap();
    assert_eq!(buffer, &data[..SHARD as usize]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_streaming_writer_refuses_oversize_chunks_and_writes_after_the_short_tail() {
    let d = drive().await;
    let mut w = new_bitrot_writer(d.api(), &ShardFileSpec { origvolume: BUCKET, volume: BUCKET, file_path: FILE, length: SHARD + 4, algo: HIGHWAY_HASH256_S, shard_size: SHARD }, shard_io());
    assert!(
        w.write(&payload(SHARD as usize + 1)).await.is_err(),
        "larger than the shard size"
    );
    assert_eq!(w.write(&[]).await.unwrap(), 0, "an empty write is a no-op");
    w.write(&payload(SHARD as usize)).await.unwrap();
    w.write(&payload(4)).await.unwrap(); // the short tail finishes the stream
    assert!(w.write(&payload(1)).await.is_err(), "nothing may follow the short tail");
    let errs = close_bitrot_writers(&mut [Some(w)]).await;
    assert!(errs[0].is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn whole_file_bitrot_verifies_against_the_recorded_sum() {
    let d = drive().await;
    let data = payload(200);
    let mut w = new_bitrot_writer(d.api(), &ShardFileSpec { origvolume: BUCKET, volume: BUCKET, file_path: FILE, length: data.len() as i64, algo: SHA256, shard_size: SHARD }, shard_io());
    w.write(&data).await.unwrap();
    let sum = bitrot_writer_sum(&mut w).expect("whole-file writers know their sum");
    assert_eq!(sum.len(), 32);
    let errs = close_bitrot_writers(&mut [Some(w)]).await;
    assert!(errs[0].is_none());
    assert_eq!(
        std::fs::read(d.path("bucket/obj/part.1")).unwrap(),
        data,
        "whole bitrot stores the plain file"
    );

    let mut r = new_bitrot_reader(d.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: FILE, till_offset: data.len() as i64, algo: SHA256, shard_size: SHARD }, sum.clone());
    let mut buffer = vec![0u8; data.len()];
    assert_eq!(r.read_at(&mut buffer, 0).await.unwrap(), data.len());
    assert_eq!(buffer, data);

    let mut wrong = sum;
    wrong[0] ^= 0xff;
    let mut r = new_bitrot_reader(d.api(), Vec::new(), &ShardReadSpec { volume: BUCKET, file_path: FILE, till_offset: data.len() as i64, algo: SHA256, shard_size: SHARD }, wrong);
    assert!(s3lite_errkit::has(
        &r.read_at(&mut buffer, 0).await.unwrap_err(),
        &SE::FileCorrupt
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn closing_a_missing_writer_reports_disk_not_found() {
    let mut ws: Vec<Option<ShardWriter>> = vec![None];
    let errs = close_bitrot_writers(&mut ws).await;
    assert!(s3lite_errkit::has(errs[0].as_ref().unwrap(), &SE::DiskNotFound));
}

#[test]
fn the_start_up_self_tests_pass() {
    bitrot_self_test();
    erasure_self_test();
}
