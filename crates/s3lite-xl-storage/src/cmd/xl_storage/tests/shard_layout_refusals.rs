//! Metadata whose erasure layout the shard format refuses is corrupt: the checks of a part answer so, they make up no
//! length for it.

use super::*;
use s3lite_types::cmd::{CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND};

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
async fn a_part_check_of_metadata_without_a_usable_layout_is_corrupt_metadata() {
    let (storage, _dir) = open_drive("check-parts-layout", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    for (data_blocks, block_size) in [(0, 1_048_576), (4, 0), (4, -1)] {
        let error = storage.check_parts(&ctx, "photos", "obj", object_of_layout(data_blocks, block_size)).await.unwrap_err();
        assert!(is(&error, StorageError::FileCorrupt), "{data_blocks} {block_size}: {error:#}");
    }

    let checked = storage.check_parts(&ctx, "photos", "obj", object_of_layout(4, 1_048_576)).await.unwrap();
    assert_eq!(checked.results, vec![CHECK_PART_FILE_NOT_FOUND], "a usable layout checks the part file");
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

    let found = path(&object_of_layout(4, 1_048_576)).unwrap();
    assert_eq!(found, Some(format!("/volume/obj/{DATA_A}/part.1")));

    let mut large = object_of_layout(4, 1_048_576);
    large.parts[0].actual_size = 100 * 1_048_576;
    assert_eq!(path(&large).unwrap(), None, "a part too large to be read along");

    let mut unknown = object_of_layout(4, 1_048_576);
    unknown.parts[0].actual_size = -1;
    assert!(path(&unknown).unwrap().is_some(), "a part of unknown size is read along as before");

    for (data_blocks, block_size) in [(0, 1_048_576), (4, 0)] {
        let error = path(&object_of_layout(data_blocks, block_size)).unwrap_err();
        assert!(is(&error, StorageError::FileCorrupt), "{data_blocks} {block_size}: {error:#}");
    }
}
