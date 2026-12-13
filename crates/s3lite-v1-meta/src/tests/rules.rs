use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{LegacyVersion, MetadataError, ObjectVersion, Version, VersionFlags, VersionId};

use super::support::{TIME, codec, internal, journal, marker, object, other_prefix, pair, sealed, wrap};

fn refused(change: fn(&mut ObjectVersion)) -> MetadataError {
    let mut broken = object(1, TIME);
    change(&mut broken);
    codec().seal(wrap(broken), 0).unwrap_err()
}

#[test]
fn invalid_shards_times_and_sizes_are_refused() {
    assert_eq!(
        refused(|broken| broken.erasure.data_shards = 0),
        MetadataError::Invalid("shard counts")
    );
    assert_eq!(
        refused(|broken| broken.erasure.parity_shards = 3),
        MetadataError::Invalid("shard counts")
    );
    assert_eq!(
        refused(|broken| broken.modified_ns = 0),
        MetadataError::Invalid("modification time")
    );
    assert_eq!(
        refused(|broken| broken.parts.stored_sizes = vec![-1]),
        MetadataError::Invalid("part size")
    );
    let late = codec().seal(marker(1, 0), 0).unwrap_err();
    assert_eq!(late, MetadataError::Invalid("modification time"));
}

#[test]
fn part_columns_of_different_lengths_are_refused() {
    assert_eq!(
        refused(|broken| broken.parts.stored_sizes = vec![]),
        MetadataError::Invalid("part columns")
    );
    assert_eq!(
        refused(|broken| broken.parts.client_sizes = Some(vec![])),
        MetadataError::Invalid("part columns")
    );
    assert_eq!(
        refused(|broken| broken.parts.etags = Some(vec![])),
        MetadataError::Invalid("part columns")
    );
    assert_eq!(
        refused(|broken| broken.parts.indexes = Some(vec![])),
        MetadataError::Invalid("part columns")
    );
}

#[test]
fn request_markers_and_the_default_class_are_not_stored() {
    let mut noisy = object(1, TIME);
    noisy.system = Some(
        ["tier-free-versionID", "tier-free-marker", "healing", "data-mov", "crc"]
            .iter()
            .map(|name| internal(name, "1"))
            .collect(),
    );
    noisy.user = Some(vec![
        pair("x-amz-storage-class", "STANDARD"),
        pair("X-Amz-Storage-Class", "COLD"),
    ]);
    let Version::Object(kept) = sealed(wrap(noisy)).version else {
        panic!("object")
    };
    assert_eq!(kept.system, Some(vec![internal("crc", "1")]));
    assert_eq!(kept.user, Some(vec![pair("X-Amz-Storage-Class", "COLD")]));
}

fn flags_of(system: Vec<(Vec<u8>, Vec<u8>)>, restore: Option<&str>) -> VersionFlags {
    let mut built = object(1, TIME);
    built.system = Some(system);
    built.user = restore.map(|value| vec![pair("x-amz-restore", value)]);
    sealed(wrap(built)).flags
}

#[test]
fn flags_mirror_the_metadata() {
    let plain = flags_of(Vec::new(), None);
    assert!(plain.data_on_drive && !plain.inline_data && !plain.free_version);
    let other = (
        format!("{}inline-data", other_prefix().to_uppercase()).into_bytes(),
        b"true".to_vec(),
    );
    assert!(flags_of(vec![other], None).inline_data);
    let gone = vec![internal("transition-status", "complete")];
    assert!(!flags_of(gone.clone(), None).data_on_drive);
    assert!(!flags_of(gone.clone(), Some("ongoing-request=\"true\"")).data_on_drive);
    let restored = "ongoing-request=\"false\", expiry-date=\"Fri, 21 Dec 2012 00:00:00 GMT\"";
    assert!(flags_of(gone.clone(), Some(restored)).data_on_drive);
    assert!(flags_of(gone, Some("ongoing-request=false")).data_on_drive);
    assert!(flags_of(vec![internal("transition-status", "pending")], None).data_on_drive);
    assert_eq!(sealed(marker(1, TIME)).flags, VersionFlags::default());
}

#[test]
fn the_fingerprint_ignores_what_differs_between_drives() {
    let first = sealed(wrap(object(1, TIME))).fingerprint;
    let mut other_drive = object(1, TIME);
    other_drive.erasure.shard_index = 4;
    assert_eq!(sealed(wrap(other_drive)).fingerprint, first);
    let mut empty_etags = object(1, TIME);
    empty_etags.parts.etags = Some(vec![Vec::new()]);
    assert_eq!(sealed(wrap(empty_etags)).fingerprint, first);
    let mut changed = object(1, TIME);
    changed.user = Some(vec![pair("etag", "abd")]);
    assert_ne!(sealed(wrap(changed)).fingerprint, first);
}

#[test]
fn the_fingerprint_ignores_the_order_of_entries() {
    let mut forward = object(1, TIME);
    forward.user = Some(vec![pair("a", "1"), pair("b", "2")]);
    let mut backward = object(1, TIME);
    backward.user = Some(vec![pair("b", "2"), pair("a", "1")]);
    assert_eq!(sealed(wrap(forward)).fingerprint, sealed(wrap(backward)).fingerprint);
    let mut none = object(1, TIME);
    none.parts.client_sizes = None;
    let mut empty = object(1, TIME);
    empty.parts = s3lite_stored_model::Parts {
        client_sizes: Some(Vec::new()),
        ..Default::default()
    };
    none.parts = Default::default();
    assert_eq!(sealed(wrap(empty)).fingerprint, sealed(wrap(none)).fingerprint);
}

#[test]
fn a_legacy_entry_is_carried_unchanged() {
    let body = b"\x83\xa4Type\x03\xa5V1Obj\x80\xa1v\x00".to_vec();
    let legacy = Version::Legacy(LegacyVersion {
        id: VersionId([5; 16]),
        modified_ns: TIME,
        body,
    });
    assert_eq!(codec().seal(legacy.clone(), 0).unwrap_err(), MetadataError::OlderForm);
    let mut built = journal(vec![wrap(object(1, TIME + 1))]);
    let entry = s3lite_stored_model::VersionEntry {
        version: legacy,
        fingerprint: [9; 4],
        flags: VersionFlags::default(),
        writer_stamp: 0,
    };
    built.versions.push(entry);
    let record = codec().encode(&built).unwrap();
    assert_eq!(codec().decode(&record).unwrap(), built);
}

#[test]
fn internal_keys_are_moved_out_of_the_user_metadata() {
    let mut mixed = object(1, TIME);
    mixed.system = None;
    mixed.user = Some(vec![internal("crc", "1"), pair("etag", "abc")]);
    let Version::Object(split) = sealed(wrap(mixed)).version else {
        panic!("object")
    };
    assert_eq!(split.system, Some(vec![internal("crc", "1")]));
    assert_eq!(split.user, Some(vec![pair("etag", "abc")]));
}
