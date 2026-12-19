use super::*;
use crate::cmd::{PartsAudit, TIME_SENTINEL, check_object_with_all_parts, common_e_tag, common_time, count_part_not_success, list_online_disks};
use crate::drive_tests::version_of;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    CHECK_PART_DISK_NOT_FOUND, CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND,
    CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND,
};
use s3lite_types::cmd::ChecksumInfo;
use s3lite_types::reloc::erasure::{BitrotStreamSpec, HIGHWAY_HASH256_S, SHA256, bitrot_verify, conv_part_err_to_int};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

#[test]
fn metadata_comparison_uses_the_elected_revision_and_always_checks_part_count() {
    let latest = version_of("photos/cover", 12, 200);
    assert!(!meta_is_corrupted(&latest, &latest, false, 6, true));

    let mut older = latest.clone();
    older.mod_time = Timestamp::from_secs_nanos(190, 0);
    assert!(meta_is_corrupted(&older, &latest, false, 6, true));
    assert!(!meta_is_corrupted(&older, &latest, true, 6, true));

    let mut other_data = latest.clone();
    other_data.data_dir = "00000000-0000-0000-0000-000000000009".into();
    assert!(meta_is_corrupted(&other_data, &latest, false, 6, true));
    assert!(!meta_is_corrupted(&other_data, &latest, true, 6, true));

    let mut other_tag = latest.clone();
    other_tag.metadata.insert("etag".into(), "different".into());
    assert!(meta_is_corrupted(&other_tag, &latest, true, 6, true));
    assert!(!meta_is_corrupted(&other_tag, &latest, false, 6, true));

    let mut missing_part = latest.clone();
    missing_part.parts.clear();
    assert!(meta_is_corrupted(&missing_part, &latest, true, 6, false));
    assert!(meta_is_corrupted(&missing_part, &latest, false, 6, false));
}

#[test]
fn only_trusted_distribution_can_disqualify_matching_metadata() {
    let latest = version_of("photos/cover", 12, 200);
    let mut narrow = latest.clone();
    narrow.erasure.data_blocks = 2;
    narrow.erasure.parity_blocks = 2;
    narrow.erasure.distribution = vec![1, 2, 3, 4];
    assert!(narrow.is_valid());
    assert!(meta_is_corrupted(&narrow, &latest, false, 6, true));
    assert!(!meta_is_corrupted(&narrow, &latest, false, 6, false));

    let mut invalid = latest.clone();
    invalid.erasure.index = 0;
    assert!(meta_is_corrupted(&invalid, &latest, false, 6, true));
    assert!(!meta_is_corrupted(&invalid, &latest, false, 6, false));

    let marker = FileInfo { deleted: true, ..Default::default() };
    assert!(!meta_is_corrupted(&marker, &marker, false, 6, true));

    let mut copies: Vec<_> = (0..6)
        .map(|index| {
            let mut file = latest.clone();
            file.erasure.index = index + 1;
            file
        })
        .collect();
    copies[0].erasure = narrow.erasure;
    copies[1].erasure.index = 1;
    copies[2].erasure.index = 2;
    assert!(erasure_distribution_reliable(&copies, 6), "three disagreements are allowed");
    copies[3].erasure.index = 1;
    assert!(!erasure_distribution_reliable(&copies, 6), "four disagreements invalidate the distribution");
    copies[3] = marker;
    copies[4] = invalid;
    assert!(erasure_distribution_reliable(&copies, 6), "markers and invalid metadata do not vote");
}

#[test]
fn read_selection_uses_the_latest_tied_time_then_the_common_version_tag() {
    let now = Timestamp::from_secs_nanos(200, 7);
    let before = Timestamp::from_secs_nanos(200, 3);
    let times = [before, now, before, now, *TIME_SENTINEL, Timestamp::default()];
    assert_eq!(common_time(&times, 2), now);
    assert_eq!(common_time(&times, 3), *TIME_SENTINEL);

    let tags = ["tag-a", "tag-b", "tag-b", "tag-a", ""].map(str::to_string);
    assert_eq!(common_e_tag(&tags, 2), "tag-a");
    assert!(common_e_tag(&tags, 3).is_empty());

    let mut copies = vec![
        version_of("photos/cover", 12, 101),
        version_of("photos/cover", 12, 102),
        version_of("photos/cover", 12, 103),
        version_of("photos/cover", 12, 104),
    ];
    copies[1].version_id = NULL_VERSION_ID.into();
    copies[2].version_id = "00000000-0000-0000-0000-000000000004".into();
    copies[2].metadata.insert("etag".into(), "other-tag".into());
    let no_drives = vec![None; copies.len()];
    let errors = [None, None, None, Some(StorageError::FileNotFound.into())];

    let (online, time, tag) = list_online_disks(&no_drives, &copies, &errors, 2);
    assert!(online.iter().all(Option::is_none));
    assert_eq!(time, *TIME_SENTINEL);
    assert_eq!(tag, "etag-1", "empty and explicit null versions share a vote");

    let (_, _, tag) = list_online_disks(&no_drives, &copies, &errors, 3);
    assert!(tag.is_empty(), "a failed copy cannot supply the third vote");
}

#[tokio::test]
async fn offline_part_audit_preserves_each_drive_status_in_both_projections() {
    let mut latest = version_of("photos/cover", 12, 200);
    let mut second = latest.parts[0].clone();
    second.number = 2;
    latest.parts.push(second);
    let mut drives = vec![None; 4];
    let mut metas = vec![FileInfo::default(); 4];
    let errors = [
        None,
        Some(StorageError::FileVersionNotFound.into()),
        Some(StorageError::VolumeNotFound.into()),
        Some(StorageError::FaultyDisk.into()),
    ];
    let audit = PartsAudit {
        latest_meta: &latest,
        filter_by_e_tag: false,
        bucket: "photos",
        object: "cover",
        scan_mode: crate::admin_types::HEAL_NORMAL_SCAN,
    };
    let (by_drive, by_part) =
        check_object_with_all_parts(&Ctx::background(), &mut drives, &mut metas, &errors, &audit).await;
    let expected = [
        CHECK_PART_DISK_NOT_FOUND,
        CHECK_PART_FILE_NOT_FOUND,
        CHECK_PART_VOLUME_NOT_FOUND,
        CHECK_PART_UNKNOWN,
    ];
    assert_eq!(by_part.len(), 2);
    for part in 0..2 {
        assert_eq!(by_part[&part], expected);
        assert_eq!(count_part_not_success(&by_part[&part]), 4);
    }
    assert_eq!(by_drive.len(), 4);
    for (drive, status) in expected.into_iter().enumerate() {
        assert_eq!(by_drive[&drive], [status; 2]);
    }
    assert_eq!(count_part_not_success(&[CHECK_PART_SUCCESS, CHECK_PART_FILE_NOT_FOUND]), 1);
    assert!(drives.iter().all(Option::is_none));
}

#[tokio::test]
async fn inline_audit_uses_the_stored_checksum_of_the_selected_part() {
    let mut meta = version_of("photos/cover", 12, 200);
    meta.parts[0].number = 4;
    meta.erasure.checksums = vec![
        ChecksumInfo { part_number: 1, algorithm: SHA256, hash: vec![0; 32] },
        ChecksumInfo {
            part_number: 4,
            algorithm: SHA256,
            hash: hex::decode("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").unwrap(),
        },
    ];
    assert_eq!(verify_inline_data(&meta, b"abc").await, CHECK_PART_SUCCESS);
    assert_eq!(verify_inline_data(&meta, b"abd").await, CHECK_PART_FILE_CORRUPT);
}

// A shard file of blocks of at most `shard_size` bytes, hashed as the drives hash them.
fn streamed(data: &[u8], shard_size: usize) -> Vec<u8> {
    let mut file = Vec::new();
    for block in data.chunks(shard_size) {
        let mut hash = HIGHWAY_HASH256_S.new();
        hash.write_from(block).unwrap();
        file.extend(hash.sum(&[]));
        file.extend_from_slice(block);
    }
    file
}

// The check through the shard format answers as the stream check of the drives does, for sound and damaged data.
#[tokio::test]
async fn inline_streaming_data_is_judged_as_the_stream_check_judges_it() {
    let mut meta = version_of("photos/cover", 12, 200);
    meta.erasure.data_blocks = 2;
    meta.erasure.block_size = 8;
    meta.size = 11;
    meta.erasure.checksums = Vec::new();
    let sound = streamed(b"abcdef", 4);
    let mut flipped_hash = sound.clone();
    flipped_hash[36] ^= 1;
    let mut flipped_data = sound.clone();
    flipped_data[32] ^= 1;
    let longer = [sound.clone(), vec![0]].concat();
    let cases = [&sound[..], &flipped_hash, &flipped_data, &sound[..sound.len() - 1], &longer, b""];
    for (case, data) in cases.into_iter().enumerate() {
        let spec = BitrotStreamSpec { want_size: data.len() as i64, part_size: 6, shard_size: 4, algo: HIGHWAY_HASH256_S };
        let drives = bitrot_verify(&mut std::io::Cursor::new(data), spec, &[]).await;
        let expected = if case == 0 { CHECK_PART_SUCCESS } else { CHECK_PART_FILE_CORRUPT };
        assert_eq!(conv_part_err_to_int(drives.as_ref().err()), expected, "case {case}");
        assert_eq!(verify_inline_data(&meta, data).await, expected, "case {case}");
    }
}

// Metadata the shard format refuses holds no part: no length is made up for it, not even that of no bytes.
#[tokio::test]
async fn inline_streaming_data_of_metadata_without_a_usable_geometry_is_corrupt() {
    let mut meta = version_of("photos/cover", 12, 200);
    meta.erasure.checksums = Vec::new();
    meta.erasure.block_size = 0;
    assert_eq!(verify_inline_data(&meta, b"").await, CHECK_PART_FILE_CORRUPT);
    assert_eq!(verify_inline_data(&meta, b"abc").await, CHECK_PART_FILE_CORRUPT);

    meta.erasure.block_size = 8;
    meta.erasure.data_blocks = 300;
    assert_eq!(verify_inline_data(&meta, b"").await, CHECK_PART_FILE_CORRUPT);

    meta.erasure.data_blocks = 4;
    meta.erasure.parity_blocks = 300;
    assert_eq!(verify_inline_data(&meta, b"").await, CHECK_PART_FILE_CORRUPT);

    meta.erasure.parity_blocks = 2;
    meta.size = -1;
    assert_eq!(verify_inline_data(&meta, b"").await, CHECK_PART_FILE_CORRUPT);
}

// A whole-file digest is over the bytes as they are, whatever the layout of the metadata says.
#[tokio::test]
async fn inline_data_with_a_legacy_digest_is_checked_without_a_layout() {
    let mut meta = version_of("photos/cover", 12, 200);
    meta.erasure.block_size = 0;
    meta.erasure.checksums = vec![ChecksumInfo {
        part_number: 1,
        algorithm: SHA256,
        hash: hex::decode("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").unwrap(),
    }];
    assert_eq!(verify_inline_data(&meta, b"abc").await, CHECK_PART_SUCCESS);
    assert_eq!(verify_inline_data(&meta, b"abd").await, CHECK_PART_FILE_CORRUPT);

    // a number that is no algorithm vouches for nothing
    meta.erasure.checksums[0].algorithm = s3lite_types::reloc::erasure::BitrotAlgorithm(99);
    assert_eq!(verify_inline_data(&meta, b"abc").await, CHECK_PART_FILE_CORRUPT);
}
