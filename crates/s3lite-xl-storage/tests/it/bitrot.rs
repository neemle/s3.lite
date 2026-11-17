//! Bitrot: part files protected by streaming HighwayHash256S are verified by VerifyFile, size-checked by CheckParts,
//! and
//! whole-file checksums are verified by ReadFile with a BitrotVerifier.
use crate::common::*;
use s3lite_ports::ports::storage::{FileSlice, StoragePath};
use s3lite_types::cmd::{
    checkPartFileCorrupt, checkPartFileNotFound, checkPartSuccess, newFileInfo, ChecksumInfo, FileInfo, ObjectPartInfo,
    StorageError as SE,
};
use s3lite_types::reloc::erasure::{
    bitrotShardFileSize, bitrotVerify, BitrotStreamSpec, HighwayHash256S, NewBitrotVerifier, SHA256,
};
use uuid::Uuid;

const BUCKET: &str = "bucket-a";
const OBJECT: &str = "obj";

async fn drive(tag: &str) -> Drive {
    let d = open_drive(tag);
    d.api().MakeVol(&ctx(), BUCKET.to_string()).await.unwrap();
    d
}

/// The file a streaming-bitrot writer produces for one shard that fits into a single bitrot block: hash, then data.
fn streaming_file(payload: &[u8]) -> Vec<u8> {
    let mut h = HighwayHash256S.New();
    h.Write(payload).unwrap();
    let mut out = h.Sum(&[]);
    out.extend_from_slice(payload);
    out
}

/// A 2+2 object with one part of `part_size` bytes protected by HighwayHash256S.
fn object_info(part_size: i64) -> FileInfo {
    let mut fi = newFileInfo(OBJECT, 2, 2);
    fi.Volume = BUCKET.to_string();
    fi.Name = OBJECT.to_string();
    fi.DataDir = Uuid::new_v4().to_string();
    fi.Size = part_size;
    fi.Erasure.Index = 1;
    fi.Parts = vec![ObjectPartInfo {
        Number: 1,
        Size: part_size,
        ActualSize: part_size,
        ..Default::default()
    }];
    fi.Erasure.Checksums = vec![ChecksumInfo {
        PartNumber: 1,
        Algorithm: HighwayHash256S,
        Hash: Vec::new(),
    }];
    fi
}

/// Writes the shard file of `fi`'s first part with the given payload (as a drive would hold it) and returns its path.
async fn put_part(d: &Drive, fi: &FileInfo, file: Vec<u8>) -> String {
    let rel = format!("{OBJECT}/{}/part.1", fi.DataDir);
    d.api()
        .WriteAll(&ctx(), BUCKET.into(), rel.clone(), file)
        .await
        .unwrap();
    format!("{BUCKET}/{rel}")
}

fn shard_payload(fi: &FileInfo) -> Vec<u8> {
    let n = fi.Erasure.ShardFileSize(fi.Parts[0].Size) as usize;
    (0..n).map(|i| (i * 31 % 251) as u8).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verify_file_accepts_an_intact_streaming_part() {
    let d = drive("bitok").await;
    let fi = object_info(1000);
    put_part(&d, &fi, streaming_file(&shard_payload(&fi))).await;
    let r = d
        .api()
        .VerifyFile(&ctx(), BUCKET.into(), OBJECT.into(), fi)
        .await
        .unwrap();
    assert_eq!(r.Results, vec![checkPartSuccess]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verify_file_flags_every_single_flipped_byte() {
    let d = drive("bitflip").await;
    let fi = object_info(64);
    let good = streaming_file(&shard_payload(&fi));
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 0x01;
        put_part(&d, &fi, bad).await;
        let r = d
            .api()
            .VerifyFile(&ctx(), BUCKET.into(), OBJECT.into(), fi.clone())
            .await
            .unwrap();
        assert_eq!(
            r.Results,
            vec![checkPartFileCorrupt],
            "flipping byte {i} of {} must be detected",
            good.len()
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verify_file_flags_truncated_and_extended_files() {
    let d = drive("bitsize").await;
    let fi = object_info(1000);
    let good = streaming_file(&shard_payload(&fi));
    for len in [0, 1, 31, 32, 33, good.len() - 1] {
        put_part(&d, &fi, good[..len].to_vec()).await;
        let r = d
            .api()
            .VerifyFile(&ctx(), BUCKET.into(), OBJECT.into(), fi.clone())
            .await
            .unwrap();
        assert_eq!(
            r.Results,
            vec![checkPartFileCorrupt],
            "a {len}-byte file is not a valid {}-byte shard file",
            good.len()
        );
    }
    let mut longer = good.clone();
    longer.push(0);
    put_part(&d, &fi, longer).await;
    let r = d
        .api()
        .VerifyFile(&ctx(), BUCKET.into(), OBJECT.into(), fi)
        .await
        .unwrap();
    assert_eq!(
        r.Results,
        vec![checkPartFileCorrupt],
        "trailing bytes are corruption too"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verify_file_reports_a_missing_part() {
    let d = drive("bitmiss").await;
    let fi = object_info(1000);
    let r = d
        .api()
        .VerifyFile(&ctx(), BUCKET.into(), OBJECT.into(), fi)
        .await
        .unwrap();
    assert_eq!(r.Results, vec![checkPartFileNotFound]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn check_parts_compares_sizes_only() {
    let d = drive("checkparts").await;
    let fi = object_info(1000);
    let file = streaming_file(&shard_payload(&fi));
    let r = d
        .api()
        .CheckParts(&ctx(), BUCKET.into(), OBJECT.into(), fi.clone())
        .await
        .unwrap();
    assert_eq!(r.Results, vec![checkPartFileNotFound], "no part file yet");

    // The expected size is the shard payload size (without the 32-byte bitrot hash): a file that lost only a few
    // bytes of its last block still passes, a file shorter than the payload does not (pinned, Go parity).
    put_part(&d, &fi, file[..file.len() - 1].to_vec()).await;
    let r = d
        .api()
        .CheckParts(&ctx(), BUCKET.into(), OBJECT.into(), fi.clone())
        .await
        .unwrap();
    assert_eq!(
        r.Results,
        vec![checkPartSuccess],
        "one byte short is within the hash header's slack"
    );
    put_part(&d, &fi, file[..file.len() - 33].to_vec()).await;
    let r = d
        .api()
        .CheckParts(&ctx(), BUCKET.into(), OBJECT.into(), fi.clone())
        .await
        .unwrap();
    assert_eq!(
        r.Results,
        vec![checkPartFileCorrupt],
        "a file shorter than the shard payload is reported"
    );

    let mut flipped = file.clone();
    flipped[40] ^= 0xff;
    put_part(&d, &fi, flipped).await;
    let r = d
        .api()
        .CheckParts(&ctx(), BUCKET.into(), OBJECT.into(), fi)
        .await
        .unwrap();
    assert_eq!(
        r.Results,
        vec![checkPartSuccess],
        "CheckParts does not read content: only VerifyFile catches flips"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn check_parts_on_a_missing_volume_reports_volume_not_found() {
    let d = drive("checkvol").await;
    let r = d
        .api()
        .CheckParts(&ctx(), "no-such-volume".into(), OBJECT.into(), object_info(10))
        .await;
    assert!(r.is_err() || r.unwrap().Results[0] != checkPartSuccess);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_file_verifies_a_whole_file_checksum() {
    let d = drive("wholesum").await;
    let data: Vec<u8> = (0..4096u32).map(|i| (i % 253) as u8).collect();
    d.api()
        .WriteAll(&ctx(), BUCKET.into(), "whole".into(), data.clone())
        .await
        .unwrap();
    let mut h = SHA256.New();
    h.Write(&data).unwrap();
    let sum = h.Sum(&[]);

    let mut buf = vec![0u8; data.len()];
    let mut ok = NewBitrotVerifier(SHA256, sum.clone());
    let n = d
        .api()
        .ReadFile(
            &ctx(),
            StoragePath::new(BUCKET, "whole"),
            FileSlice {
                offset: 0,
                buf: &mut buf,
            },
            Some(&mut ok),
        )
        .await
        .unwrap();
    assert_eq!(n as usize, data.len());
    assert_eq!(buf, data);

    let mut wrong = sum;
    wrong[0] ^= 1;
    let mut bad = NewBitrotVerifier(SHA256, wrong);
    let mut buf2 = vec![0u8; data.len()];
    let err = d
        .api()
        .ReadFile(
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
    assert!(is_storage_err(&err, &SE::FileCorrupt), "{err:#}");
}

/// The streaming-bitrot stream spec the shared verify tests use: 500-byte parts, 512 KiB shards.
fn spec(wantSize: i64) -> BitrotStreamSpec {
    BitrotStreamSpec { wantSize, partSize: 500, shardSize: 524_288, algo: HighwayHash256S }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_shared_verify_function_agrees_with_the_drive() {
    // bitrotVerify / bitrotShardFileSize live in s3lite-types (the erasure layer uses them too): same answers here.
    assert_eq!(bitrotShardFileSize(500, 524_288, HighwayHash256S), 500 + 32);
    assert_eq!(
        bitrotShardFileSize(500, 524_288, SHA256),
        500,
        "whole-file algorithms add nothing"
    );
    let payload: Vec<u8> = vec![9u8; 500];
    let file = streaming_file(&payload);
    let mut rd = std::io::Cursor::new(file.clone());
    bitrotVerify(&mut rd, spec(file.len() as i64), &[]).await.unwrap();
    let mut bad = file.clone();
    bad[100] ^= 1;
    let mut rd = std::io::Cursor::new(bad);
    let err = bitrotVerify(&mut rd, spec(file.len() as i64), &[]).await.unwrap_err();
    assert!(is_storage_err(&err, &SE::FileCorrupt), "{err:#}");
}
