//! Metadata whose erasure layout the shard format refuses is corrupt: the checks of a part answer so, they make up no
//! length for it.

use super::*;
use crate::prelude::Result;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::cmd::{CHECK_PART_FILE_CORRUPT, CHECK_PART_SUCCESS, CheckPartsResp, ChecksumInfo};
use s3lite_types::reloc::erasure::SHA256;

/// An object of one part of ten bytes in a data directory, with the layout `erasure` (blocks of `block_size` bytes).
fn object_of_layout(data_blocks: usize, block_size: i64) -> FileInfo {
    let mut info = new_file_info("obj", 4, 2);
    info.data_dir = DATA_A.to_string();
    info.erasure.data_blocks = data_blocks;
    info.erasure.block_size = block_size;
    info.parts = vec![ObjectPartInfo { number: 1, size: 10, actual_size: 10, ..Default::default() }];
    info
}

#[tokio::test]
async fn a_part_check_of_metadata_without_a_usable_layout_finds_it_corrupt_whatever_the_file_holds() {
    let (storage, _dir) = open_drive("check-parts-layout", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    let refused = |result: Result<Box<CheckPartsResp>>| result.is_err_and(|error| s3lite_errkit::has(&error, &StorageError::FileCorrupt));

    for (data_blocks, block_size) in [(0, 1_048_576), (4, 0), (4, -1)] {
        let checked = storage.check_parts(&ctx, "photos", "obj", object_of_layout(data_blocks, block_size)).await;
        assert!(refused(checked), "{data_blocks} {block_size}");
    }
    // an empty shard file is no part of a layout the shard format refuses
    storage.write_all(&ctx, "photos", &format!("obj/{DATA_A}/part.1"), Vec::new()).await.unwrap();
    let checked = storage.check_parts(&ctx, "photos", "obj", object_of_layout(4, 0)).await;
    assert!(refused(checked), "an empty file under a zero block size");
    storage.write_all(&ctx, "photos", &format!("obj/{DATA_A}/part.1"), vec![1u8; 3]).await.unwrap();

    let checked = storage.check_parts(&ctx, "photos", "obj", object_of_layout(4, 1_048_576)).await.unwrap();
    assert_eq!(checked.results, vec![CHECK_PART_SUCCESS], "a usable layout holds the file to the 3 bytes a shard of 10 takes");
    let mut longer = object_of_layout(4, 1_048_576);
    longer.parts[0].size = 100;
    let checked = storage.check_parts(&ctx, "photos", "obj", longer).await.unwrap();
    assert_eq!(checked.results, vec![CHECK_PART_FILE_CORRUPT], "and finds a file of 3 bytes short of the 25 a shard of 100 takes");
}

#[tokio::test]
async fn a_verification_of_a_part_of_metadata_without_a_usable_layout_finds_the_part_corrupt() {
    let (storage, _dir) = open_drive("verify-layout", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    let verified = storage.verify_file(&ctx, "photos", "obj", object_of_layout(0, 1_048_576)).await.unwrap();
    assert_eq!(verified.results, vec![CHECK_PART_FILE_CORRUPT]);
    let verified = storage.verify_file(&ctx, "photos", "obj", object_of_layout(4, 0)).await.unwrap();
    assert_eq!(verified.results, vec![CHECK_PART_FILE_CORRUPT]);
}

#[tokio::test]
async fn the_part_read_along_with_the_metadata_is_found_only_by_a_usable_layout() {
    let (storage, _dir) = open_drive("small-part-layout", FORMAT);
    let path = |info: &FileInfo| storage.small_part_path(info, "/volume", "obj");

    let found = path(&object_of_layout(4, 1_048_576));
    assert_eq!(found, Some(format!("/volume/obj/{DATA_A}/part.1")));

    let mut large = object_of_layout(4, 1_048_576);
    large.parts[0].actual_size = 100 * 1_048_576;
    assert_eq!(path(&large), None, "a part too large to be read along");

    let mut unknown = object_of_layout(4, 1_048_576);
    unknown.parts[0].actual_size = -1;
    assert!(path(&unknown).is_some(), "a part of unknown size is read along as before");

    // The read along is optional: what the shard format refuses is read as any other part, never failed.
    for (data_blocks, block_size) in [(0, 1_048_576), (4, 0)] {
        assert_eq!(path(&object_of_layout(data_blocks, block_size)), None, "{data_blocks} {block_size}");
    }
    let mut odd_size = object_of_layout(4, 1_048_576);
    odd_size.parts[0].actual_size = -2;
    assert_eq!(path(&odd_size), None);
}

#[tokio::test]
async fn a_whole_file_digest_is_verified_whatever_layout_the_metadata_has() {
    let (storage, _dir) = open_drive("verify-legacy-layout", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    storage.write_all(&ctx, "photos", &format!("obj/{DATA_A}/part.1"), b"abc".to_vec()).await.unwrap();
    let digest = |bytes: &[u8]| {
        let mut hasher = SHA256.new();
        hasher.write_from(bytes).unwrap();
        hasher.sum(&[])
    };
    let mut info = object_of_layout(0, 0);
    info.parts = vec![ObjectPartInfo { number: 1, size: 3, actual_size: 3, ..Default::default() }];
    info.erasure.checksums = vec![ChecksumInfo { part_number: 1, algorithm: SHA256, hash: digest(b"abc") }];
    let verified = storage.verify_file(&ctx, "photos", "obj", info.clone()).await.unwrap();
    assert_eq!(verified.results, vec![CHECK_PART_SUCCESS], "an older object without a block size in its metadata");

    info.erasure.checksums[0].hash = digest(b"abd");
    let verified = storage.verify_file(&ctx, "photos", "obj", info).await.unwrap();
    assert_eq!(verified.results, vec![CHECK_PART_FILE_CORRUPT], "the digest still decides");
}
