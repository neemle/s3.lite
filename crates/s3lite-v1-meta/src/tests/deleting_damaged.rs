//! Versions that cannot be read: the server removes a marker without reading it and refuses every delete that has to read
//! a version, and the codec does the same without losing what it cannot read.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_stored_model::{
    Journal, Listed, MetadataError, ShardCounts, UnreadableVersion, Version, VersionEntry, VersionFlags, VersionId,
    VersionKind,
};
use s3lite_types::cmd::FileInfo;

use super::deleting_support::{delete_alike, record_of, removal, removal_of_tiered, tiered};
use super::support::{file, marker, object, pieces, wrap};
use super::writing_support::{FIRST, SECOND, THIRD, info, marker_info, settings};
use crate::delete::delete_version;
use crate::drive_format;

/// The record with the body of the version at `place` damaged, the header as it was.
fn damaged(record: &[u8], place: usize) -> Vec<u8> {
    let mut entries = pieces(record);
    entries[place].1 = vec![0xc1];
    file(3, 3, &entries)
}

#[test]
fn a_version_that_cannot_be_read_is_removed_only_where_the_server_does_not_read_it() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let objects = record_of(setup, &[info(SECOND, 200), info(FIRST, 100)]);
    let markers = record_of(setup, &[info(SECOND, 200), marker_info(FIRST, 100)]);
    let tiers = record_of(setup, &[info(SECOND, 200), tiered(FIRST, 100)]);
    let mut state = removal(FIRST);
    state.mark_deleted = true;
    state.replication_state.version_purge_status_internal = "PENDING".to_string();
    let mut expiry = removal(FIRST);
    expiry.expire_restored = true;
    let mut freed = removal(FIRST);
    freed.set_tier_free_version();
    let mut marking = state.clone();
    marking.deleted = true;
    marking.mod_time = marker_info(THIRD, 300).mod_time;
    for (shape, record) in [("object", &objects), ("marker", &markers), ("tier", &tiers)] {
        let broken = damaged(record, 1);
        for (case, asked) in [
            ("removed", removal(FIRST)),
            ("removed with its free version", removal_of_tiered(FIRST, "66666666-6666-4666-8666-666666666666")),
            ("state", state.clone()),
            ("marking", marking.clone()),
            ("expiry", expiry.clone()),
            ("free version", freed.clone()),
            ("another", removal(SECOND)),
        ] {
            let case = format!("{shape} {case}");
            delete_alike(setup, &broken, std::slice::from_ref(&asked), false, &case);
            delete_alike(setup, &broken, std::slice::from_ref(&asked), true, &case);
        }
    }
}

fn unreadable(id: u8, kind: VersionKind) -> Version {
    Version::Unreadable(UnreadableVersion {
        id: VersionId([id; 16]),
        modified_ns: 5,
        kind,
        reason: MetadataError::Corrupt("body"),
        body: vec![1],
    })
}

fn text(id: u8) -> String {
    uuid::Uuid::from_bytes([id; 16]).to_string()
}

fn asked(id: u8) -> FileInfo {
    removal(&text(id))
}

/// A journal of the one version, its entry saying `kind` whatever the version is.
fn held(version: Version, kind: VersionKind) -> Journal {
    let mut listed = Listed::of(&version);
    listed.kind = kind;
    let entry = VersionEntry {
        version,
        listed,
        fingerprint: [0; 4],
        flags: VersionFlags::default(),
        shards: ShardCounts::default(),
        writer_stamp: 0,
        carried: None,
    };
    Journal { versions: vec![entry], ..Journal::default() }
}

/// What a delete says of a journal whose entry says a kind the version is not; the journal is not changed.
fn refused(kind: VersionKind, version: Version, file_info: &FileInfo) -> String {
    let format = drive_format(settings(MetaPrefix::S3lite, i64::MAX));
    let mut found = held(version, kind);
    let before = found.clone();
    let error = delete_version(&format, &mut found, file_info).unwrap_err();
    assert_eq!(found, before, "nothing is changed");
    error.to_string()
}

fn purging(mut file_info: FileInfo) -> FileInfo {
    file_info.mark_deleted = true;
    file_info.replication_state.version_purge_status_internal = "PENDING".to_string();
    file_info
}

#[test]
fn a_version_that_is_not_what_its_header_says_is_refused_as_corrupt() {
    let corrupt = MetadataError::Corrupt("header").to_string();
    let mut deleted = purging(asked(1));
    deleted.deleted = true;
    deleted.mod_time = marker_info(THIRD, 300).mod_time;
    assert_eq!(refused(VersionKind::Legacy, wrap(object(1, 5)), &asked(1)), corrupt);
    assert_eq!(refused(VersionKind::DeleteMarker, wrap(object(1, 5)), &deleted), corrupt);
    assert_eq!(refused(VersionKind::Object, marker(1, 5), &purging(asked(1))), corrupt);
    assert_eq!(refused(VersionKind::Object, marker(1, 5), &asked(1)), corrupt);
    // only an object can be restored, and the server leaves what is not one alone
    let format = drive_format(settings(MetaPrefix::S3lite, i64::MAX));
    let mut expiry = asked(1);
    expiry.expire_restored = true;
    let mut found = held(marker(1, 5), VersionKind::DeleteMarker);
    assert_eq!(delete_version(&format, &mut found, &expiry).unwrap(), "");
}

#[test]
fn a_version_that_cannot_be_read_is_refused_with_its_reason_and_left_as_it_is() {
    let reason = MetadataError::Corrupt("body").to_string();
    let mut expiry = asked(1);
    expiry.expire_restored = true;
    let mut freed = asked(1);
    freed.set_tier_free_version();
    for kind in [VersionKind::Object, VersionKind::Legacy] {
        for file_info in [asked(1), purging(asked(1)), expiry.clone(), freed.clone()] {
            assert_eq!(refused(kind, unreadable(1, kind), &file_info), reason, "{kind:?}");
        }
    }
    let kind = VersionKind::DeleteMarker;
    for file_info in [purging(asked(1)), expiry, freed] {
        assert_eq!(refused(kind, unreadable(1, kind), &file_info), reason);
    }
    // a marker that cannot be read is removed all the same
    let format = drive_format(settings(MetaPrefix::S3lite, i64::MAX));
    let mut found = held(unreadable(1, kind), kind);
    assert_eq!(delete_version(&format, &mut found, &asked(1)).unwrap(), "");
    assert!(found.versions.is_empty());
}

#[test]
fn a_checksum_that_cannot_be_read_is_refused_with_the_words_of_the_reader_and_one_that_differs_as_corrupt() {
    use super::support::container;
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let sound = container(&[3, 3, 0], &[]);
    let mut nil = sound.clone();
    let at = nil.len() - 5;
    nil[at] = 0xc0;
    let cut = sound[..sound.len() - 3].to_vec();
    let mut differing = sound.clone();
    let last = differing.len() - 1;
    differing[last] ^= 1;
    for (case, record) in [("not an integer", &nil), ("cut short", &cut), ("differing", &differing)] {
        delete_alike(setup, record, &[removal(FIRST)], false, case);
    }
}
