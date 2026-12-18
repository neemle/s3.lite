//! What the server loses and the codec keeps: where the server's delete or rename would hand back the data of a version
//! that stays, or leave the content of a tier with nothing that tracks it, the codec does neither. Each test states the
//! safe behaviour; the deviation from the server is deliberate.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Journal, Version, VersionEntry, VersionFlags, VersionId, VersionKind};
use s3lite_types::cmd::{FileInfo, StorageError};

use super::deleting::{apart, inline};
use super::deleting_support::{
    delete_alike, naming_only, record_of, removal, removal_of_tiered, server_delete, tiered,
};
use super::support::{marker, object, wrap};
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
fn a_record_that_is_full_refuses_a_delete_it_has_no_room_to_track_even_where_the_data_is_shared() {
    let roomy = settings(MetaPrefix::S3lite, i64::MAX);
    let tight = settings(MetaPrefix::S3lite, 2);
    let record = record_of(roomy, &[tiered(FIRST, 100), info(SECOND, 200), info(THIRD, 300)]);
    let mut deleting = removal_of_tiered(FIRST, FREE);
    for (case, marked) in [("free version only", false), ("under a marker", true)] {
        deleting.deleted = marked;
        deleting.mod_time = marker_info(THIRD, 400).mod_time;
        let server = server_delete(tight, &record, std::slice::from_ref(&deleting), false);
        assert!(server.is_ok(), "{case}: the server drops the failure and leaves the content of the tier untracked");
        let error = drive_format(tight).without_versions(&record, std::slice::from_ref(&deleting), false).unwrap_err();
        assert!(matches!(error.downcast_ref::<StorageError>(), Some(StorageError::MaxVersionsExceeded)), "{case}: {error:#}");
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
