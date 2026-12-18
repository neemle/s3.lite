//! Where the bytes of a version are cleaned although another version keeps the data directory, and the limit of versions
//! under the free version of tiered content. Each test states the safe behaviour; where the server is not the reference
//! the comment says so.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::InlineData;

use s3lite_stored_model::Version;
use s3lite_types::cmd::{FileInfo, StorageError};

use super::deleting::{apart, inline};
use super::deleting_support::{delete_alike, record_of, removal, removal_of_tiered, tiered};
use super::writing_support::{DIR, FIRST, SECOND, THIRD, info, settings};
use crate::drive_format;

const FREE: &str = "66666666-6666-4666-8666-666666666666";

fn moving(id: &str) -> FileInfo {
    let mut found = removal(id);
    found.transition_status = "complete".to_string();
    found.transitioned_obj_name = "moved-name".to_string();
    found.transition_version_id = "moved-version".to_string();
    found.transition_tier = "ARCHIVE".to_string();
    found
}

fn keys(record: &[u8], setup: s3lite_types::cmd::XlMetaSettings) -> Vec<Vec<u8>> {
    let journal = drive_format(setup).decode(record).unwrap();
    journal.inline.iter().map(|item| item.key.clone()).collect()
}

#[test]
fn the_shard_of_a_replaced_inline_version_goes_although_another_version_keeps_the_directory() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    // a metadata-only copy: the null version is inline, and the other one keeps its data in the same directory
    let record = record_of(setup, &[inline("", 100, 1), info(SECOND, 200)]);
    assert_eq!(keys(&record, setup), vec![b"null".to_vec()]);
    let renamed = format.with_renamed_version(&record, &apart("", 300), false).unwrap();
    assert!(renamed.old_data_dir.is_empty(), "the directory stays protected: the other version reads it");
    assert!(keys(&renamed.record, setup).is_empty(), "the stale shard under the null version is not read ahead of the data");
}

#[test]
fn the_shard_of_an_inline_version_that_moves_to_its_tier_goes_although_the_directory_is_shared() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[inline(FIRST, 100, 1), info(SECOND, 200)]);
    let mut journal = format.decode(&record).unwrap();
    journal.inline.push(InlineData { key: DIR.as_bytes().to_vec(), shard: vec![9; 3] });
    let record = format.encode(&journal).unwrap();
    let deleted = format.without_versions(&record, &[moving(FIRST)], false).unwrap();
    assert!(deleted.data_dirs.is_empty(), "the other version still keeps its data in the directory");
    // the shard the directory keys is the other version's, and stays
    assert_eq!(keys(&deleted.record.unwrap(), setup), vec![DIR.as_bytes().to_vec()]);
}

#[test]
fn a_purge_that_is_recorded_leaves_the_data_to_the_delete_that_completes_it() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[inline(FIRST, 100, 1), apart(SECOND, 200)]);
    let mut pending = removal(FIRST);
    pending.mark_deleted = true;
    pending.replication_state.version_purge_status_internal = "PENDING".to_string();
    let recorded = format.without_versions(&record, &[pending], false).unwrap();
    assert!(recorded.data_dirs.is_empty());
    let recorded = recorded.record.unwrap();
    assert_eq!(keys(&recorded, setup).len(), 1, "the version and its shard are still there");
    // the purge completes: the version goes, with its shard, and the directory is told to be removed
    let completed = format.without_versions(&recorded, &[removal(FIRST)], false).unwrap();
    assert_eq!(completed.data_dirs, vec![DIR.to_string()]);
    let left = completed.record.unwrap();
    assert!(keys(&left, setup).is_empty(), "no shard is left behind for a version that is gone");
    assert_eq!(format.decode(&left).unwrap().versions.len(), 1);
}

#[test]
fn the_free_version_of_tiered_content_is_added_where_the_record_has_room_for_it() {
    let roomy = settings(MetaPrefix::S3lite, i64::MAX);
    let limited = settings(MetaPrefix::S3lite, 3);
    let record = record_of(roomy, &[tiered(FIRST, 100), info(SECOND, 200), apart(THIRD, 300)]);
    // the delete removes a version, and the free version takes its place
    delete_alike(limited, &record, &[removal_of_tiered(FIRST, FREE)], false, "room after the removal");
    let deleted = drive_format(limited).without_versions(&record, &[removal_of_tiered(FIRST, FREE)], false).unwrap();
    assert_eq!(drive_format(limited).decode(&deleted.record.unwrap()).unwrap().versions.len(), 3);
    // a record the limit is already over has no room for it either, and the delete goes on: it took a version out
    let tight = settings(MetaPrefix::S3lite, 2);
    let deleted = drive_format(tight).without_versions(&record, &[removal_of_tiered(FIRST, FREE)], false).unwrap();
    assert_eq!(drive_format(tight).decode(&deleted.record.unwrap()).unwrap().versions.len(), 3);
}

#[test]
fn an_overwrite_of_a_tiered_null_version_needs_the_room_of_its_free_version() {
    let roomy = settings(MetaPrefix::S3lite, i64::MAX);
    let record = record_of(roomy, &[tiered("", 100), info(SECOND, 200)]);
    let mut asked = info("", 300);
    asked.metadata.extend(removal_of_tiered("", FREE).metadata);
    // the version that arrives takes the place of the null version, so the free version needs a place of its own
    let room = settings(MetaPrefix::S3lite, 3);
    let renamed = drive_format(room).with_renamed_version(&record, &asked, false).unwrap();
    assert_eq!(renamed.versions, 3);
    let full = settings(MetaPrefix::S3lite, 2);
    let error = drive_format(full).with_renamed_version(&record, &asked, false).unwrap_err();
    assert!(matches!(error.downcast_ref::<StorageError>(), Some(StorageError::MaxVersionsExceeded)), "{error:#}");
}

fn without_shards(record: &[u8], setup: s3lite_types::cmd::XlMetaSettings) -> Vec<u8> {
    let format = drive_format(setup);
    let mut journal = format.decode(record).unwrap();
    for entry in &mut journal.versions {
        if let Version::Object(object) = &mut entry.version {
            object.erasure.data_shards = 0;
        }
    }
    format.encode(&journal).unwrap()
}

#[test]
fn a_tiered_version_with_no_shards_is_tracked_when_it_is_overwritten_and_can_be_deleted() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    // the loader of the server reads a body that says no shards, and keeps the reference to the tier in it
    let record = without_shards(&record_of(setup, &[tiered("", 100), info(SECOND, 200)]), setup);
    let mut asked = info("", 300);
    asked.metadata.extend(removal_of_tiered("", FREE).metadata);
    let renamed = format.with_renamed_version(&record, &asked, false).unwrap();
    assert_eq!(renamed.versions, 3, "the free version tracks the content of the tier");
    let deleted = format.without_versions(&record, &[removal_of_tiered("", FREE)], false).unwrap();
    assert_eq!(format.decode(&deleted.record.unwrap()).unwrap().versions.len(), 2);
}

#[test]
fn the_shard_under_the_id_goes_when_a_marker_takes_the_id_or_the_restored_copy_expires() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[inline(FIRST, 100, 1), info(SECOND, 200)]);
    let mut marking = removal(FIRST);
    marking.deleted = true;
    marking.mod_time = super::writing_support::marker_info(THIRD, 400).mod_time;
    let deleted = format.without_versions(&record, &[marking], false).unwrap();
    assert!(deleted.data_dirs.is_empty(), "the other version keeps the directory");
    assert!(keys(&deleted.record.unwrap(), setup).is_empty(), "the marker of the same id does not keep the shard of the object");

    let mut restored = tiered(FIRST, 100);
    restored.data = Some(vec![1; 3]);
    restored.metadata.insert("x-s3lite-internal-inline-data".to_string(), "true".to_string());
    let record = record_of(setup, &[restored, info(SECOND, 200)]);
    assert_eq!(keys(&record, setup).len(), 1);
    let mut expiring = removal(FIRST);
    expiring.expire_restored = true;
    let expired = format.without_versions(&record, &[expiring], false).unwrap();
    let left = expired.record.unwrap();
    assert_eq!(format.decode(&left).unwrap().versions.len(), 2, "the object stays");
    assert!(keys(&left, setup).is_empty(), "the restored copy that was kept inline goes");
}
