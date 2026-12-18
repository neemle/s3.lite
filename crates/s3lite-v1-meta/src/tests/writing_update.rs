//! The codec updates the metadata of a version as the server's writer does, and writes nothing it should not.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{
    Journal, Listed, MetadataError, ShardCounts, UnreadableVersion, Version, VersionEntry, VersionFlags, VersionId,
    VersionKind,
};
use s3lite_types::cmd::StorageError;
use s3lite_types::domain::types::typed_errors::RequestError;

use super::writing_support::{FIRST, SECOND, THIRD, info, marker_info, prefixes, same_add, same_update, server_update, settings};
use crate::drive_format;
use crate::write::update;

fn record_of(prefix: MetaPrefix) -> Vec<u8> {
    let setup = settings(prefix, i64::MAX);
    let mut record = same_add(setup, &[], &info(FIRST, 100), "object");
    record = same_add(setup, &record, &marker_info(SECOND, 200), "marker");
    same_add(setup, &record, &info("", 50), "null version")
}

#[test]
fn metadata_is_updated_as_the_server_updates_it() {
    for prefix in prefixes() {
        let record = record_of(prefix);
        let setup = settings(prefix, i64::MAX);
        let mut found = info(FIRST, 0);
        found.mod_time = Default::default();
        found.metadata.clear();
        same_update(setup, &record, &found, "nothing to change");
        let mut found = info(FIRST, 500);
        for key in ["x-amz-meta-a", "X-Amz-Meta-A", "x-s3lite-internal-a", "X-S3lite-Internal-B", "etag"] {
            found.metadata.insert(key.to_string(), "new".to_string());
        }
        same_update(setup, &record, &found, "metadata and time");
        let mut null = info("null", 10);
        null.metadata.insert("x-s3lite-internal-healing".to_string(), "v".to_string());
        same_update(setup, &record, &null, "the null version");
    }
}

#[test]
fn a_version_that_is_not_an_object_or_not_there_is_not_updated() {
    let prefix = MetaPrefix::S3lite;
    let record = record_of(prefix);
    let setup = settings(prefix, i64::MAX);
    let format = drive_format(setup);
    let refused = format.with_updated_metadata(&record, &marker_info(SECOND, 300)).unwrap_err();
    assert!(matches!(refused.downcast_ref::<RequestError>(), Some(RequestError::MethodNotAllowed)));
    assert_eq!(refused.to_string(), server_update(setup, &record, &marker_info(SECOND, 300)).unwrap_err().to_string());
    let refused = format.with_updated_metadata(&record, &info(THIRD, 300)).unwrap_err();
    assert!(matches!(refused.downcast_ref::<StorageError>(), Some(StorageError::FileVersionNotFound)));
    assert!(format.with_updated_metadata(&record, &info("not-an-id", 300)).is_err());
}

#[test]
fn a_record_that_cannot_be_loaded_is_no_starting_point() {
    let format = drive_format(settings(MetaPrefix::S3lite, i64::MAX));
    let record = record_of(MetaPrefix::S3lite);
    let mut broken = record.clone();
    let last = broken.len() - 1;
    broken[last] ^= 0xff;
    let refused = format.with_updated_metadata(&broken, &info(FIRST, 300)).unwrap_err();
    assert!(matches!(refused.downcast_ref::<StorageError>(), Some(StorageError::FileCorrupt)));
    let expected = server_update(settings(MetaPrefix::S3lite, i64::MAX), &broken, &info(FIRST, 300)).unwrap_err();
    assert_eq!(refused.to_string(), expected.to_string());
    assert!(format.with_updated_metadata(b"not a record", &info(FIRST, 300)).is_err());
}

fn journal_with(version: Version, kind: VersionKind) -> Journal {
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

#[test]
fn a_version_that_cannot_be_read_is_not_updated_and_stays_as_it_was() {
    let format = drive_format(settings(MetaPrefix::S3lite, i64::MAX));
    let id = VersionId([1; 16]);
    let unreadable = UnreadableVersion {
        id,
        modified_ns: 1,
        kind: VersionKind::Object,
        reason: MetadataError::Corrupt("body"),
        body: vec![1, 2, 3],
    };
    let mut journal = journal_with(Version::Unreadable(unreadable), VersionKind::Object);
    let before = journal.clone();
    let mut found = info(FIRST, 100);
    found.version_id = uuid::Uuid::from_bytes(id.0).to_string();
    let refused = update(&format, &mut journal, &found).unwrap_err();
    assert_eq!(refused.to_string(), MetadataError::Corrupt("body").to_string());
    assert_eq!(journal, before);
    let marker = super::support::marker(1, 5);
    let mut journal = journal_with(marker, VersionKind::Object);
    let before = journal.clone();
    let refused = update(&format, &mut journal, &found).unwrap_err();
    assert_eq!(refused.to_string(), MetadataError::Corrupt("header").to_string());
    assert_eq!(journal, before);
}

#[test]
fn a_version_that_would_not_be_valid_after_the_update_is_not_written() {
    let format = drive_format(settings(MetaPrefix::S3lite, i64::MAX));
    let mut object = super::support::object(1, 5);
    object.erasure.data_shards = 0;
    let mut journal = journal_with(super::support::wrap(object), VersionKind::Object);
    let before = journal.clone();
    let mut found = info(FIRST, 100);
    found.version_id = uuid::Uuid::from_bytes([1; 16]).to_string();
    let refused = update(&format, &mut journal, &found).unwrap_err();
    assert_eq!(refused.to_string(), "internal error: invalid version entry generated");
    assert_eq!(journal, before);
}
