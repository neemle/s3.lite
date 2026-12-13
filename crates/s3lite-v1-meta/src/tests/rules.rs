use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{MetadataError, ObjectVersion, Version};

use super::support::{TIME, codec, internal, marker, object, pair, sealed, wrap};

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
        refused(|broken| broken.parts.client_sizes = None),
        MetadataError::Invalid("part columns")
    );
    assert_eq!(
        refused(|broken| broken.parts.etags = Some(vec![b"a".to_vec(), b"b".to_vec()])),
        MetadataError::Invalid("part columns")
    );
    assert_eq!(
        refused(|broken| broken.parts.indexes = Some(vec![])),
        MetadataError::Invalid("part columns")
    );
}

#[test]
fn request_markers_are_not_stored_and_the_default_class_is_kept() {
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
    assert_eq!(
        kept.user,
        Some(vec![
            pair("x-amz-storage-class", "STANDARD"),
            pair("X-Amz-Storage-Class", "COLD")
        ])
    );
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
