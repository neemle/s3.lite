//! What the server loses and the codec keeps: where the server's delete or rename would hand back the data of a version
//! that stays, or leave the content of a tier with nothing that tracks it, the codec does neither. Each test states the
//! safe behaviour; the deviation from the server is deliberate.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{InlineData, Journal, Version, VersionEntry, VersionFlags, VersionId, VersionKind};
use s3lite_types::cmd::{FileInfo, StorageError};

use super::deleting::{apart, inline};
use super::deleting_support::{
    delete_alike, naming_only, record_of, removal, removal_of_tiered, server_delete, tiered,
};
use super::support::{marker, object, pieces, wrap};
use super::writing_support::{DIR, FIRST, SECOND, THIRD, info, marker_info, settings};
use crate::delete::delete_version;
use crate::drive_format;

const FREE: &str = "66666666-6666-4666-8666-666666666666";

fn purging(id: &str) -> FileInfo {
    let mut found = removal(id);
    found.mark_deleted = true;
    found.replication_state.version_purge_status_internal = "PENDING".to_string();
    found
}

#[test]
fn a_purge_that_is_only_recorded_leaves_the_data_of_its_version_where_it_is() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[inline(FIRST, 100, 1), info(SECOND, 200)]);
    let before = format.decode(&record).unwrap();
    assert_eq!(before.inline.len(), 1);
    let deleted = format.without_versions(&record, &[purging(FIRST)], false).unwrap();
    assert!(deleted.data_dirs.is_empty(), "no directory is handed back to be trashed while the version names it");
    let after = format.decode(&deleted.record.unwrap()).unwrap();
    assert_eq!(after.inline, before.inline, "the inline data of the version is kept");
    assert_eq!(after.versions.len(), 2, "and so is the version");
    // the same record as the server makes of it, the data it hands back for trashing left out
    delete_alike(setup, &record, &[purging(FIRST)], false, "inline");
    let held = record_of(setup, &[apart(FIRST, 100), info(SECOND, 200)]);
    let deleted = format.without_versions(&held, &[purging(FIRST)], false).unwrap();
    assert!(deleted.data_dirs.is_empty(), "the data of an object on the drive is not trashed either");
    delete_alike(setup, &held, &[purging(FIRST)], false, "on the drive");
}

#[test]
fn a_version_whose_body_cannot_be_read_still_protects_the_directory_it_names() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let record = record_of(setup, &[info(SECOND, 200), info(FIRST, 100)]);
    let unreadable = naming_only(&record, 0, DIR);
    delete_alike(setup, &unreadable, &[removal(FIRST)], false, "removed");
    let deleted = drive_format(setup).without_versions(&unreadable, &[removal(FIRST)], false).unwrap();
    assert!(deleted.data_dirs.is_empty(), "the version that stays still keeps its data there");
    let elsewhere = naming_only(&record, 0, "55555555-5555-4555-8555-555555555555");
    delete_alike(setup, &elsewhere, &[removal(FIRST)], false, "a directory of its own");
    let nameless = super::support::file(3, 3, &{
        let mut entries = super::support::pieces(&record);
        entries[0].1 = vec![0xc1];
        entries
    });
    delete_alike(setup, &nameless, &[removal(FIRST)], false, "a body that names nothing");
}

fn entry(version: Version, kind: VersionKind) -> VersionEntry {
    let mut listed = s3lite_stored_model::Listed::of(&version);
    listed.kind = kind;
    VersionEntry {
        version,
        listed,
        fingerprint: [0; 4],
        flags: VersionFlags { data_on_drive: true, ..VersionFlags::default() },
        shards: s3lite_stored_model::ShardCounts::default(),
        writer_stamp: 0,
        carried: None,
    }
}

#[test]
fn a_version_that_is_no_object_names_no_directory_to_protect() {
    let format = drive_format(settings(MetaPrefix::S3lite, i64::MAX));
    let asked = removal(&uuid::Uuid::from_bytes([1; 16]).to_string());
    let versions = vec![entry(wrap(object(1, 5)), VersionKind::Object), entry(marker(2, 5), VersionKind::Object)];
    let mut journal = Journal { versions, ..Journal::default() };
    let left = delete_version(&format, &mut journal, &asked).unwrap();
    assert_eq!(left, uuid::Uuid::from_bytes([101; 16]).to_string(), "a marker that says it is an object keeps no data");
    assert_eq!(journal.versions.len(), 1);
    assert_eq!(journal.versions[0].listed.id, VersionId([2; 16]));
}

#[test]
fn a_delete_is_never_blocked_by_the_room_for_the_free_version_it_leaves() {
    let roomy = settings(MetaPrefix::S3lite, i64::MAX);
    // the limit was lowered below the size of the record
    let tight = settings(MetaPrefix::S3lite, 2);
    let record = record_of(roomy, &[tiered(FIRST, 100), info(SECOND, 200), info(THIRD, 300)]);
    let format = drive_format(tight);
    let deleting = removal_of_tiered(FIRST, FREE);
    // the server drops the failure where the directory is shared and leaves the content of the tier untracked
    assert!(server_delete(tight, &record, std::slice::from_ref(&deleting), false).is_ok());
    let deleted = format.without_versions(&record, std::slice::from_ref(&deleting), false).unwrap();
    let left = format.decode(&deleted.record.unwrap()).unwrap();
    assert_eq!(left.versions.len(), 3, "the free version takes the place of the version that went: the record does not grow");
    // the marker of the delete is a version more, and what the limit refuses it refuses
    let mut marked = deleting.clone();
    marked.deleted = true;
    marked.mod_time = marker_info(THIRD, 400).mod_time;
    let error = format.without_versions(&record, std::slice::from_ref(&marked), false).unwrap_err();
    assert!(matches!(error.downcast_ref::<StorageError>(), Some(StorageError::MaxVersionsExceeded)), "{error:#}");
}

#[test]
fn a_free_version_that_cannot_be_named_fails_the_delete_whatever_else_it_leaves_or_shares() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let shared = record_of(setup, &[tiered(FIRST, 100), info(SECOND, 200)]);
    for (case, marked) in [("removed", false), ("under a marker", true)] {
        let mut asked = removal_of_tiered(FIRST, "not a uuid");
        asked.deleted = marked;
        asked.mod_time = marker_info(THIRD, 400).mod_time;
        assert!(format.without_versions(&shared, &[asked], false).is_err(), "{case}: the content of the tier is not left untracked");
    }
}

#[test]
fn a_stale_spelling_of_the_status_before_the_exact_one_does_not_hide_the_tiered_content() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[tiered("", 100)]);
    let mut journal = format.decode(&record).unwrap();
    let Version::Object(object) = &mut journal.versions[0].version else { panic!("an object") };
    let system = object.system.as_mut().unwrap();
    let at = system.iter().position(|(key, _)| key.ends_with(b"transition-status")).unwrap();
    let key = system[at].0.clone();
    let cut = key.len() - "transition-status".len();
    let mut stale = key.clone();
    for (place, byte) in stale[..cut].iter_mut().enumerate() {
        if place == 0 || key[place - 1] == b'-' {
            *byte = byte.to_ascii_uppercase();
        }
    }
    system.insert(0, (stale, b"pending".to_vec()));
    let record = format.encode(&journal).unwrap();
    let mut asked = info("", 300);
    asked.metadata = removal_of_tiered("", FREE).metadata;
    let renamed = format.with_renamed_version(&record, &asked, false).unwrap();
    assert_eq!(renamed.versions, 2, "the exact key says the content is held by a tier, so a free version tracks it");
}

#[test]
fn the_data_a_version_that_stays_reads_is_kept_when_a_copy_that_holds_none_is_deleted() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[inline(FIRST, 100, 1), info(SECOND, 200)]);
    let mut journal = format.decode(&record).unwrap();
    journal.inline.push(InlineData { key: DIR.as_bytes().to_vec(), shard: vec![9; 3] });
    let record = format.encode(&journal).unwrap();
    let deleted = format.without_versions(&record, &[removal(FIRST)], false).unwrap();
    assert!(deleted.data_dirs.is_empty(), "the other version keeps its data in the directory");
    let left = format.decode(&deleted.record.unwrap()).unwrap();
    assert_eq!(left.inline.len(), 1, "{:?}", left.inline);
    assert_eq!(left.inline[0].key, DIR.as_bytes(), "the shard the directory keys stays, the one of the deleted version goes");
}

fn writing(id: &str, free: &str) -> FileInfo {
    let mut found = info(id, 300);
    found.metadata.extend(removal_of_tiered(id, free).metadata);
    found
}

#[test]
fn the_null_version_is_replaced_the_same_whether_it_is_asked_for_by_an_empty_id_or_by_its_name() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[tiered("", 100), apart(SECOND, 200)]);
    let by_name = format.with_renamed_version(&record, &writing("null", FREE), false).unwrap();
    let by_nothing = format.with_renamed_version(&record, &writing("", FREE), false).unwrap();
    assert_eq!(by_nothing.versions, 3, "the object, the one that stays and the free version of the tier content");
    assert_eq!(by_name.versions, by_nothing.versions, "the content of the tier is tracked either way");
}

#[test]
fn a_version_with_a_negative_size_of_a_part_can_still_be_deleted_and_is_kept_as_it_was_written() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[info(FIRST, 100), apart(SECOND, 200)]);
    let mut journal = format.decode(&record).unwrap();
    for entry in &mut journal.versions {
        if let Version::Object(object) = &mut entry.version {
            assert!(!object.parts.stored_sizes.is_empty());
            object.parts.stored_sizes.iter_mut().for_each(|size| *size = -1);
        }
    }
    let damaged = format.encode(&journal).unwrap();
    let guard = format.decode(&damaged).unwrap();
    assert!(guard.versions.iter().all(|entry| matches!(entry.version, Version::Unreadable(_))), "written before the guard");
    delete_alike(setup, &damaged, &[removal(FIRST)], false, "the older one");
    delete_alike(setup, &damaged, &[removal(SECOND)], false, "the newer one");
    let deleted = format.without_versions(&damaged, &[removal(SECOND)], false).unwrap();
    assert_eq!(deleted.data_dirs.len(), 1);
    let left = deleted.record.unwrap();
    assert_eq!(pieces(&left)[0].1, pieces(&damaged)[1].1, "the version that stays is not written again");
}
