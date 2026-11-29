use std::sync::Arc;

use s3lite_admin_types::{HEAL_DEEP_SCAN, HEAL_NORMAL_SCAN};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, ChecksumInfo, FileInfo,
    StorageError,
};
use s3lite_types::reloc::erasure::SHA256;

use crate::cmd::{
    PartsAudit, TIME_SENTINEL, check_object_with_all_parts, filter_online_disks_inplace, list_online_disks,
};
use crate::drive_tests::{Drive, drive_slots, numbered_drives};
use crate::it_tests::common::version_of;

fn six_copies() -> Vec<FileInfo> {
    (1..=6)
        .map(|index| {
            let mut file = version_of("cover", 12, 200);
            file.erasure.index = index;
            file
        })
        .collect()
}

#[test]
fn online_selection_keeps_only_valid_drives_for_the_elected_time_or_tag() {
    let drives = drive_slots(&numbered_drives(6));
    let mut copies = six_copies();
    copies[3].erasure.index = 0;
    copies[4].mod_time = Timestamp::from_secs_nanos(190, 0);
    let errors = [None, None, None, None, None, Some(StorageError::DiskNotFound.into())];
    let (online, time, tag) = list_online_disks(&drives, &copies, &errors, 3);
    assert_eq!(time, copies[0].mod_time);
    assert!(tag.is_empty());
    assert_eq!(
        online.iter().map(Option::is_some).collect::<Vec<_>>(),
        [true, true, true, false, false, false]
    );

    for (index, copy) in copies.iter_mut().enumerate() {
        copy.mod_time = Timestamp::from_secs_nanos(200 + index as i64, 0);
    }
    copies[2].metadata.insert("etag".into(), "different".into());
    let (mut online, time, tag) = list_online_disks(&drives, &copies, &errors, 3);
    assert_eq!(time, *TIME_SENTINEL);
    assert_eq!(tag, "etag-1");
    assert_eq!(
        online.iter().map(Option::is_some).collect::<Vec<_>>(),
        [true, true, false, false, true, false]
    );
    copies[4].xlv1 = true;
    filter_online_disks_inplace(&copies[0], &copies, &mut online);
    assert_eq!(
        online.iter().map(Option::is_some).collect::<Vec<_>>(),
        [true, true, false, false, false, false]
    );
}

#[tokio::test]
async fn part_audits_choose_the_correct_drive_call_and_drop_stale_metadata() {
    let good = Arc::new(Drive {
        part_status: vec![CHECK_PART_SUCCESS],
        ..Default::default()
    });
    let missing = Arc::new(Drive {
        part_status: vec![CHECK_PART_FILE_NOT_FOUND],
        ..Default::default()
    });
    let refused = Arc::new(Drive {
        part_status: vec![CHECK_PART_SUCCESS],
        check_error: Some(StorageError::FileCorrupt),
        ..Default::default()
    });
    let stale = Arc::new(Drive::default());
    let inline = Arc::new(Drive::default());
    let tiered = Arc::new(Drive::default());
    let drives = [
        good.clone(),
        missing.clone(),
        refused.clone(),
        stale.clone(),
        inline.clone(),
        tiered.clone(),
    ];
    let mut copies = six_copies();
    copies[3].mod_time = Timestamp::from_secs_nanos(190, 0);
    let mut hash = SHA256.new();
    hash.write_from(b"abc").unwrap();
    copies[4].data = Some(b"abc".to_vec());
    copies[4].erasure.checksums = vec![ChecksumInfo {
        part_number: 1,
        algorithm: SHA256,
        hash: hash.sum(&[]),
    }];
    copies[5].transition_status = "complete".into();
    let errors = [None, None, None, None, None, None];
    let latest = copies[0].clone();

    for (mode, refused_status) in [
        (HEAL_NORMAL_SCAN, CHECK_PART_FILE_CORRUPT),
        (HEAL_DEEP_SCAN, CHECK_PART_SUCCESS),
    ] {
        let mut online = drive_slots(&drives);
        let mut metas = copies.clone();
        let audit = PartsAudit {
            latest_meta: &latest,
            filter_by_e_tag: false,
            bucket: "photos",
            object: "cover",
            scan_mode: mode,
        };
        let (by_drive, by_part) =
            check_object_with_all_parts(&Ctx::background(), &mut online, &mut metas, &errors, &audit).await;
        let expected = [
            CHECK_PART_SUCCESS,
            CHECK_PART_FILE_NOT_FOUND,
            refused_status,
            CHECK_PART_FILE_CORRUPT,
            CHECK_PART_SUCCESS,
            CHECK_PART_UNKNOWN,
        ];
        assert_eq!(by_part[&0], expected);
        for (disk, status) in expected.into_iter().enumerate() {
            assert_eq!(by_drive[&disk], [status]);
        }
        assert!(online[3].is_none());
        assert!(!metas[3].is_valid());
    }
    for drive in [good, missing, refused] {
        assert_eq!(drive.checks.lock().unwrap().len(), 1);
        assert_eq!(drive.verifications.lock().unwrap().len(), 1);
    }
    for drive in [stale, inline, tiered] {
        assert!(drive.checks.lock().unwrap().is_empty());
        assert!(drive.verifications.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn a_zero_byte_version_can_keep_an_inline_part_but_a_delete_marker_skips_the_drive() {
    let drive = Arc::new(Drive::default());
    let mut metadata = version_of("empty", 0, 200);
    metadata.erasure.data_blocks = 1;
    metadata.erasure.parity_blocks = 0;
    metadata.erasure.distribution = vec![1];
    let mut hash = SHA256.new();
    hash.write_from(b"").unwrap();
    metadata.erasure.checksums = vec![ChecksumInfo {
        part_number: 1,
        algorithm: SHA256,
        hash: hash.sum(&[]),
    }];
    for (deleted, has_part) in [(false, true), (false, false), (true, false)] {
        let mut file = metadata.clone();
        file.deleted = deleted;
        if !has_part {
            file.parts.clear();
        }
        let audit = PartsAudit {
            latest_meta: &file,
            filter_by_e_tag: false,
            bucket: "photos",
            object: "empty",
            scan_mode: HEAL_NORMAL_SCAN,
        };
        let (by_drive, by_part) = check_object_with_all_parts(
            &Ctx::background(),
            &mut drive_slots(&[drive.clone()]),
            &mut vec![file.clone()],
            &[None],
            &audit,
        )
        .await;
        if has_part {
            assert_eq!(by_part[&0], [CHECK_PART_SUCCESS]);
            assert_eq!(by_drive[&0], [CHECK_PART_SUCCESS]);
        } else {
            assert!(by_part.is_empty());
            assert!(by_drive[&0].is_empty());
        }
    }
    assert_eq!(
        drive.checks.lock().unwrap().len(),
        1,
        "only the non-inline object asks the drive"
    );
}
