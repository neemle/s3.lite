//! What a consumer of the quorum of a read needs of the codec: a record of the first form as a container, and an entry listed
//! under the header of the revision the drives accepted.
use std::borrow::Cow;

use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{MetadataError, Revision, ShardCounts, Version, VersionId, VersionKind};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{ObjectPartInfo, StatInfo, StorageError, XL_META_VERSION, XlMetaV1Object, XlMetaV2};

use super::deleting_support::record_of;
use super::revision_alike::expected;
use super::writing_support::{FIRST, info, settings};
use crate::{container_of, drive_format, load_failure, revised};

fn document() -> Vec<u8> {
    let mut legacy = XlMetaV1Object::default();
    legacy.version = "1.0.1".into();
    legacy.format = "xl".into();
    legacy.stat = StatInfo { size: 10, mod_time: Timestamp::from_secs_nanos(50, 0), ..Default::default() };
    legacy.erasure = info(FIRST, 1).erasure;
    legacy.erasure.algorithm = "ReedSolomon".into();
    legacy.parts = vec![ObjectPartInfo { number: 1, size: 10, actual_size: 10, ..Default::default() }];
    legacy.data_dir = "legacy".into();
    serde_json::to_vec(&legacy).unwrap()
}

#[test]
fn a_container_is_its_own_record_and_a_document_of_the_first_form_is_the_container_the_server_converts_it_to() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[info(FIRST, 100)]);
    assert!(matches!(container_of(&record).unwrap(), Cow::Borrowed(_)));

    let document = document();
    let converted = container_of(&document).unwrap();
    let mut server = XlMetaV2::default();
    server.load_or_convert(&document).unwrap();
    let journal = format.decode(&converted).unwrap();
    assert_eq!(journal.versions.len(), server.versions.len());
    assert!(matches!(journal.versions[0].version, Version::Legacy(_)));
    assert_eq!(format.revisions(&converted).unwrap(), vec![expected(&server.versions[0], XL_META_VERSION)]);

    assert!(container_of(b"not a record").is_err());
    assert!(container_of(b"").is_err());
}

#[test]
fn an_entry_is_listed_under_the_header_of_the_revision_and_keeps_its_body() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let entry = format.decode(&record_of(setup, &[info(FIRST, 100)])).unwrap().versions.remove(0);
    let revision = Revision {
        id: VersionId([9; 16]),
        modified_ns: 77,
        kind: 2,
        fingerprint: [1, 2, 3, 4],
        flags: 0b1_0111,
        shards: ShardCounts { parity: 3, data: 5 },
        digest: [0; 32],
    };
    let listed = revised(&entry, &revision);
    assert_eq!((listed.listed.id, listed.listed.modified_ns, listed.listed.kind), (VersionId([9; 16]), 77, VersionKind::DeleteMarker));
    assert_eq!((listed.fingerprint, listed.shards), ([1, 2, 3, 4], ShardCounts { parity: 3, data: 5 }));
    assert!(listed.flags.free_version && listed.flags.data_on_drive && listed.flags.inline_data);
    assert_eq!(listed.flags.unknown, 0b1_0000);
    assert_eq!(listed.version, entry.version);
    // a kind no version has leaves the kind the entry has
    let odd = revised(&entry, &Revision { kind: 9, ..revision });
    assert_eq!(odd.listed.kind, entry.listed.kind);
    // the revision of the entry itself lists it as it is
    let same = revised(&entry, &format.revision(&entry));
    assert_eq!((same.listed, same.fingerprint, same.shards), (entry.listed, entry.fingerprint, entry.shards));
    // the time-derived flag of a data directory is left out of a revision
    assert_eq!((same.flags.free_version, same.flags.inline_data, same.flags.unknown), (entry.flags.free_version, entry.flags.inline_data, entry.flags.unknown));
}

#[test]
fn a_record_that_cannot_be_loaded_fails_with_the_words_of_the_server() {
    assert!(load_failure(MetadataError::Damaged).downcast_ref::<StorageError>().is_some_and(|error| *error == StorageError::FileCorrupt));
    assert_eq!(load_failure(MetadataError::Unrecognized).to_string(), MetadataError::Unrecognized.to_string());
}

#[test]
fn a_record_whose_checksum_does_not_match_is_a_corrupt_file_for_the_drive() {
    let error = load_failure(MetadataError::Corrupt("checksum"));
    assert!(error.downcast_ref::<StorageError>().is_some_and(|error| *error == StorageError::FileCorrupt));
    let other = load_failure(MetadataError::Corrupt("length"));
    assert_eq!(other.to_string(), MetadataError::Corrupt("length").to_string());
}
