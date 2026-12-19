use super::RestorePublication;
use crate::restore_stage::file_info_revision;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{ErasureInfo, FileInfo, ObjectPartInfo, RawFileInfo, StorageError, XlMetaV2};
use std::collections::HashMap;
use uuid::Uuid;

const RESTORED: &str = "29b51fff-18a1-40b7-a33a-729ebee63ad5";
const OTHER: &str = "3e1e64b1-ea33-42f1-aa9c-2163dba67233";
const FREE: &str = "872d9bb5-2030-4bb8-8556-3eed91656354";

fn version(version_id: &str, seconds: i64, tag: &str) -> FileInfo {
    FileInfo {
        volume: "archive".to_string(),
        name: "reports/summary".to_string(),
        version_id: version_id.to_string(),
        data_dir: "973f828f-d175-426d-a09d-56d2bcfb5810".to_string(),
        mod_time: Timestamp::from_secs_nanos(seconds, 0),
        size: 11,
        transition_status: lifecycle::TRANSITION_COMPLETE.to_string(),
        transition_tier: "COLD".to_string(),
        transitioned_obj_name: "stored-summary".to_string(),
        transition_version_id: "stored-revision".to_string(),
        parts: vec![ObjectPartInfo {
            number: 1,
            size: 11,
            ..Default::default()
        }],
        erasure: ErasureInfo {
            algorithm: "ReedSolomon".to_string(),
            block_size: 16,
            data_blocks: 2,
            parity_blocks: 2,
            index: 1,
            distribution: vec![1, 2, 3, 4],
            ..Default::default()
        },
        metadata: HashMap::from([("etag".to_string(), tag.to_string())]),
        ..Default::default()
    }
}

fn publication(version: &str) -> RestorePublication {
    RestorePublication {
        version_id: version.to_string(),
        uv: if version == "null" {
            [0; 16]
        } else {
            *Uuid::parse_str(version).unwrap().as_bytes()
        },
        ..Default::default()
    }
}

fn raw(metadata: &XlMetaV2) -> RawFileInfo {
    RawFileInfo {
        buf: Some(metadata.append_to(Vec::new()).unwrap()),
    }
}

#[test]
fn drive_metadata_selects_the_requested_version_even_when_another_is_newer() {
    let wanted = version(RESTORED, 1_700_000_000, "original");
    let newer = version(OTHER, 1_700_000_010, "newer");
    let mut metadata = XlMetaV2::default();
    metadata.add_version(wanted.clone()).unwrap();
    metadata.add_version(newer.clone()).unwrap();
    assert_eq!(metadata.versions[0].header.version_id, publication(OTHER).uv);
    let raw = raw(&metadata);

    let selected = publication(RESTORED).drive_revision(&raw, &None).unwrap();
    let expected = file_info_revision(&wanted).unwrap();
    assert_eq!((selected.id, selected.modified_ns, selected.kind, selected.fingerprint, selected.flags, selected.shards), (expected.id, expected.modified_ns, expected.kind, expected.fingerprint, expected.flags, expected.shards));
    assert_eq!(selected.digest, expected.digest);
    assert_ne!(selected.digest, file_info_revision(&newer).unwrap().digest);
}

#[test]
fn a_null_version_and_tracked_free_version_are_distinct() {
    let wanted = version("null", 1_700_000_000, "unversioned");
    let mut metadata = XlMetaV2::default();
    metadata.add_version(wanted.clone()).unwrap();
    let mut garbage_marker = FileInfo {
        version_id: "null".to_string(),
        ..Default::default()
    };
    garbage_marker.set_tier_free_version_id(FREE);
    metadata.add_free_version(garbage_marker).unwrap();
    let free = publication(FREE);
    assert!(
        metadata
            .versions
            .iter()
            .any(|entry| { entry.header.version_id == free.uv && entry.header.free_version() })
    );
    let raw = raw(&metadata);

    assert!(free.drive_revision(&raw, &None).is_none());
    let selected = publication("null").drive_revision(&raw, &None).unwrap();
    assert_eq!(selected.id.0, [0; 16]);
    assert_eq!(selected.digest, file_info_revision(&wanted).unwrap().digest);
}

#[test]
fn unreadable_missing_or_unrelated_drive_metadata_has_no_revision() {
    let request = publication(RESTORED);
    let mut metadata = XlMetaV2::default();
    metadata
        .add_version(version(RESTORED, 1_700_000_000, "original"))
        .unwrap();
    let matching = raw(&metadata);
    let read_error = Some(StorageError::DiskNotFound.into());
    assert!(request.drive_revision(&matching, &read_error).is_none());

    for unreadable in [
        RawFileInfo::default(),
        RawFileInfo {
            buf: Some(b"unreadable metadata".to_vec()),
        },
    ] {
        assert!(request.drive_revision(&unreadable, &None).is_none());
    }
    let mut unrelated = XlMetaV2::default();
    unrelated.add_version(version(OTHER, 1_700_000_010, "other")).unwrap();
    assert!(request.drive_revision(&raw(&unrelated), &None).is_none());
}
