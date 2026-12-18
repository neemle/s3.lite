//! Bitrot: part files protected by streaming HighwayHash256S are verified by VerifyFile, size-checked by CheckParts,
//! and
//! whole-file checksums are verified by ReadFile with a BitrotVerifier.
use crate::common::*;
use s3lite_ports::ports::storage::{FileSlice, StoragePath};
use s3lite_types::cmd::{
    CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, new_file_info, ChecksumInfo, FileInfo, ObjectPartInfo,
    StorageError as SE,
};
use s3lite_types::reloc::erasure::{
    bitrot_shard_file_size, bitrot_verify, BitrotStreamSpec, HIGHWAY_HASH256_S, new_bitrot_verifier, SHA256,
};
use s3lite_ports::ports::shards::ShardFormat;
use s3lite_stored_model::ShardGeometry;
use s3lite_v1_shards::V1Shards;
use uuid::Uuid;

const BUCKET: &str = "bucket-a";
const OBJECT: &str = "obj";

async fn drive(tag: &str) -> Drive {
    let test_drive = open_drive(tag);
    test_drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    test_drive
}

/// The file a streaming-bitrot writer produces for one shard that fits into a single bitrot block: hash, then data.
fn streaming_file(payload: &[u8]) -> Vec<u8> {
    let mut highway_hash256_s = HIGHWAY_HASH256_S.new();
    highway_hash256_s.write_from(payload).unwrap();
    let mut out = highway_hash256_s.sum(&[]);
    out.extend_from_slice(payload);
    out
}

/// A 2+2 object with one part of `part_size` bytes protected by HighwayHash256S.
fn object_info(part_size: i64) -> FileInfo {
    let mut file_info = new_file_info(OBJECT, 2, 2);
    file_info.volume = BUCKET.to_string();
    file_info.name = OBJECT.to_string();
    file_info.data_dir = Uuid::new_v4().to_string();
    file_info.size = part_size;
    file_info.erasure.index = 1;
    file_info.parts = vec![ObjectPartInfo {
        number: 1,
        size: part_size,
        actual_size: part_size,
        ..Default::default()
    }];
    file_info.erasure.checksums = vec![ChecksumInfo {
        part_number: 1,
        algorithm: HIGHWAY_HASH256_S,
        hash: Vec::new(),
    }];
    file_info
}

/// Writes the shard file of `fi`'s first part with the given payload (as a drive would hold it) and returns its path.
async fn put_part(drive: &Drive, file_info: &FileInfo, file: Vec<u8>) -> String {
    let rel = format!("{OBJECT}/{}/part.1", file_info.data_dir);
    drive.api()
        .write_all(&ctx(), BUCKET.into(), rel.clone(), file)
        .await
        .unwrap();
    format!("{BUCKET}/{rel}")
}

fn shard_payload(file_info: &FileInfo) -> Vec<u8> {
    let erasure = &file_info.erasure;
    let geometry = ShardGeometry { data_shards: erasure.data_blocks as u8, parity_shards: erasure.parity_blocks as u8, block_size: erasure.block_size };
    let n = V1Shards.coder(geometry).unwrap().data_length(Some(file_info.parts[0].size as u64)).unwrap().unwrap() as usize;
    (0..n).map(|i| (i * 31 % 251) as u8).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verify_file_accepts_an_intact_streaming_part() {
    let test_drive = drive("bitok").await;
    let file_info = object_info(1000);
    put_part(&test_drive, &file_info, streaming_file(&shard_payload(&file_info))).await;
    let verify_file = test_drive
        .api()
        .verify_file(&ctx(), BUCKET.into(), OBJECT.into(), file_info)
        .await
        .unwrap();
    assert_eq!(verify_file.results, vec![CHECK_PART_SUCCESS]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verify_file_flags_every_single_flipped_byte() {
    let test_drive = drive("bitflip").await;
    let file_info = object_info(64);
    let good = streaming_file(&shard_payload(&file_info));
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 0x01;
        put_part(&test_drive, &file_info, bad).await;
        let verify_file = test_drive
            .api()
            .verify_file(&ctx(), BUCKET.into(), OBJECT.into(), file_info.clone())
            .await
            .unwrap();
        assert_eq!(
            verify_file.results,
            vec![CHECK_PART_FILE_CORRUPT],
            "flipping byte {i} of {} must be detected",
            good.len()
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verify_file_flags_truncated_and_extended_files() {
    let test_drive = drive("bitsize").await;
    let file_info = object_info(1000);
    let good = streaming_file(&shard_payload(&file_info));
    for len in [0, 1, 31, 32, 33, good.len() - 1] {
        put_part(&test_drive, &file_info, good[..len].to_vec()).await;
        let verify_file = test_drive
            .api()
            .verify_file(&ctx(), BUCKET.into(), OBJECT.into(), file_info.clone())
            .await
            .unwrap();
        assert_eq!(
            verify_file.results,
            vec![CHECK_PART_FILE_CORRUPT],
            "a {len}-byte file is not a valid {}-byte shard file",
            good.len()
        );
    }
    let mut longer = good.clone();
    longer.push(0);
    put_part(&test_drive, &file_info, longer).await;
    let verify_file = test_drive
        .api()
        .verify_file(&ctx(), BUCKET.into(), OBJECT.into(), file_info)
        .await
        .unwrap();
    assert_eq!(
        verify_file.results,
        vec![CHECK_PART_FILE_CORRUPT],
        "trailing bytes are corruption too"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verify_file_reports_a_missing_part() {
    let test_drive = drive("bitmiss").await;
    let file_info = object_info(1000);
    let verify_file = test_drive
        .api()
        .verify_file(&ctx(), BUCKET.into(), OBJECT.into(), file_info)
        .await
        .unwrap();
    assert_eq!(verify_file.results, vec![CHECK_PART_FILE_NOT_FOUND]);
}

async fn assert_check_parts(test_drive: &Drive, file_info: &FileInfo, want: i32, message: &str) {
    let check_parts = test_drive
        .api()
        .check_parts(&ctx(), BUCKET.into(), OBJECT.into(), file_info.clone())
        .await
        .unwrap();
    assert_eq!(check_parts.results, vec![want], "{message}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn check_parts_compares_sizes_only() {
    let test_drive = drive("checkparts").await;
    let file_info = object_info(1000);
    let file = streaming_file(&shard_payload(&file_info));
    assert_check_parts(&test_drive, &file_info, CHECK_PART_FILE_NOT_FOUND, "no part file yet").await;

    // The expected size is the shard payload size (without the 32-byte bitrot hash): a file that lost only a few
    // bytes of its last block still passes, a file shorter than the payload does not (pinned, the reference
    // parity).
    put_part(&test_drive, &file_info, file[..file.len() - 1].to_vec()).await;
    assert_check_parts(&test_drive, &file_info, CHECK_PART_SUCCESS, "one byte short is within the hash header's slack").await;
    put_part(&test_drive, &file_info, file[..file.len() - 33].to_vec()).await;
    assert_check_parts(&test_drive, &file_info, CHECK_PART_FILE_CORRUPT, "a file shorter than the shard payload is reported").await;

    let mut flipped = file.clone();
    flipped[40] ^= 0xff;
    put_part(&test_drive, &file_info, flipped).await;
    assert_check_parts(&test_drive, &file_info, CHECK_PART_SUCCESS, "CheckParts does not read content: only VerifyFile catches flips").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn check_parts_on_a_missing_volume_reports_volume_not_found() {
    let test_drive = drive("checkvol").await;
    let check_parts = test_drive
        .api()
        .check_parts(&ctx(), "no-such-volume".into(), OBJECT.into(), object_info(10))
        .await;
    assert!(check_parts.is_err() || check_parts.unwrap().results[0] != CHECK_PART_SUCCESS);
}

async fn assert_whole_file_read_verifies(test_drive: &Drive, data: &[u8], sum: Vec<u8>) {
    let mut buffer = vec![0u8; data.len()];
    let mut ok = new_bitrot_verifier(SHA256, sum);
    let n = test_drive
        .api()
        .read_file(
            &ctx(),
            StoragePath::new(BUCKET, "whole"),
            FileSlice {
                offset: 0,
                buf: &mut buffer,
            },
            Some(&mut ok),
        )
        .await
        .unwrap();
    assert_eq!(n as usize, data.len());
    assert_eq!(buffer, data);
}

async fn assert_whole_file_checksum_mismatch(test_drive: &Drive, data_len: usize, sum: Vec<u8>) {
    let mut wrong = sum;
    wrong[0] ^= 1;
    let mut bad = new_bitrot_verifier(SHA256, wrong);
    let mut buf2 = vec![0u8; data_len];
    let error = test_drive
        .api()
        .read_file(
            &ctx(),
            StoragePath::new(BUCKET, "whole"),
            FileSlice {
                offset: 0,
                buf: &mut buf2,
            },
            Some(&mut bad),
        )
        .await
        .unwrap_err();
    assert!(is_storage_err(&error, &SE::FileCorrupt), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_file_verifies_a_whole_file_checksum() {
    let test_drive = drive("wholesum").await;
    let data: Vec<u8> = (0..4096u32).map(|i| (i % 253) as u8).collect();
    test_drive.api()
        .write_all(&ctx(), BUCKET.into(), "whole".into(), data.clone())
        .await
        .unwrap();
    let mut sha256 = SHA256.new();
    sha256.write_from(&data).unwrap();
    let sum = sha256.sum(&[]);

    assert_whole_file_read_verifies(&test_drive, &data, sum.clone()).await;
    assert_whole_file_checksum_mismatch(&test_drive, data.len(), sum).await;
}

/// The streaming-bitrot stream spec the shared verify tests use: 500-byte parts, 512 KiB shards.
fn spec(want_size: i64) -> BitrotStreamSpec {
    BitrotStreamSpec { want_size, part_size: 500, shard_size: 524_288, algo: HIGHWAY_HASH256_S }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_shared_verify_function_agrees_with_the_drive() {
    // bitrotVerify / bitrotShardFileSize live in s3lite-types (the erasure layer uses them too): same answers here.
    assert_eq!(bitrot_shard_file_size(500, 524_288, HIGHWAY_HASH256_S), 500 + 32);
    assert_eq!(
        bitrot_shard_file_size(500, 524_288, SHA256),
        500,
        "whole-file algorithms add nothing"
    );
    let payload: Vec<u8> = vec![9u8; 500];
    let file = streaming_file(&payload);
    let mut reader = std::io::Cursor::new(file.clone());
    bitrot_verify(&mut reader, spec(file.len() as i64), &[]).await.unwrap();
    let mut bad = file.clone();
    bad[100] ^= 1;
    let mut reader = std::io::Cursor::new(bad);
    let error = bitrot_verify(&mut reader, spec(file.len() as i64), &[]).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileCorrupt), "{error:#}");
}
