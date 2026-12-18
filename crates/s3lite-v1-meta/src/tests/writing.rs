//! The codec adds a version to a record as the server's writer does: the same bytes for the same inputs.
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_types::cmd::StorageError;

use super::writing_support::{FIRST, SECOND, THIRD, info, marker_info, prefixes, same_add, same_refusal, same_update, settings};
use crate::drive_format;

#[test]
fn an_object_is_written_as_the_server_writes_it() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        same_add(setup, &[], &info(FIRST, 100), "object");
        same_add(setup, &[], &info("", 100), "null version, empty id");
        same_add(setup, &[], &info("null", 100), "null version");
        same_add(setup, &[], &marker_info(FIRST, 100), "delete marker");
        let mut tiered = info(FIRST, 100);
        tiered.transition_status = "complete".to_string();
        tiered.transitioned_obj_name = "name".to_string();
        tiered.transition_version_id = "tier-version".to_string();
        tiered.transition_tier = "COLD".to_string();
        tiered.checksum = Some(vec![1, 2, 3]);
        same_add(setup, &[], &tiered, "transitioned with a checksum");
    }
}

#[test]
fn user_and_internal_metadata_are_written_in_their_places() {
    let keys = [
        "x-amz-meta-a",
        "X-Amz-Meta-A",
        "x-s3lite-meta-a",
        "X-S3lite-Meta-A",
        "x-minio-meta-a",
        "x-other-meta-a",
        "x-s3lite-internal-a",
        "X-S3lite-Internal-B",
        "x-s3lite-internal-healing",
        "x-s3lite-internal-data-mov",
        "x-s3lite-internal-tier-free-versionID",
        "x-s3lite-internal-tier-free-marker",
        "x-s3lite-internal-inline-data",
    ];
    for prefix in prefixes() {
        for key in keys {
            let mut found = info(FIRST, 100);
            found.metadata.insert(key.to_string(), "v".to_string());
            same_add(settings(prefix, i64::MAX), &[], &found, key);
        }
        let mut many = info(FIRST, 100);
        for key in keys {
            many.metadata.insert(key.to_string(), "v".to_string());
        }
        same_add(settings(prefix, i64::MAX), &[], &many, "all the keys");
        let mut marker = marker_info(FIRST, 100);
        marker.metadata.insert("x-s3lite-internal-purgestatus".to_string(), "v".to_string());
        same_add(settings(prefix, i64::MAX), &[], &marker, "marker with a key");
    }
}

#[test]
fn parts_with_tags_and_indexes_are_written_as_the_server_writes_them() {
    let setup = settings(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::S3lite, i64::MAX);
    let mut found = info(FIRST, 100);
    found.parts = (1..=3)
        .map(|number| s3lite_types::cmd::ObjectPartInfo {
            number,
            size: 10 * number as i64,
            actual_size: 9 * number as i64,
            e_tag: if number == 2 { String::new() } else { format!("tag{number}") },
            index: if number == 3 { vec![7, 8] } else { Vec::new() },
            ..Default::default()
        })
        .collect();
    same_add(setup, &[], &found, "parts");
}

#[test]
fn inline_data_is_written_as_the_server_writes_it() {
    let setup = settings(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::S3lite, i64::MAX);
    let mut inline = info(FIRST, 100);
    inline.data = Some(vec![1, 2, 3]);
    inline.metadata.insert("x-s3lite-internal-inline-data".to_string(), "true".to_string());
    let record = same_add(setup, &[], &inline, "inline data");
    let mut empty = info(SECOND, 90);
    empty.size = 0;
    empty.parts.clear();
    let record = same_add(setup, &record, &empty, "an empty object");
    let mut replaced = inline.clone();
    replaced.data = Some(vec![9, 9]);
    let record = same_add(setup, &record, &replaced, "inline data replaced");
    same_add(setup, &record, &marker_info(THIRD, 200), "marker over inline data");
}

#[test]
fn versions_are_replaced_in_place_and_sorted_by_time() {
    let setup = settings(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::S3lite, i64::MAX);
    let mut record = Vec::new();
    for (id, seconds) in [(FIRST, 100), (SECOND, 300), (THIRD, 200), ("", 250)] {
        record = same_add(setup, &record, &info(id, seconds), "insert by time");
    }
    record = same_add(setup, &record, &info(FIRST, 100), "same version, same time");
    record = same_add(setup, &record, &info(FIRST, 400), "same version, newer");
    record = same_add(setup, &record, &marker_info(SECOND, 150), "marker over an object, older");
    same_add(setup, &record, &info(THIRD, 200), "an object over a marker");
}

#[test]
fn what_the_server_refuses_the_codec_refuses_in_the_same_words() {
    let setup = settings(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::S3lite, 2);
    let mut record = Vec::new();
    for (id, seconds) in [(FIRST, 100), (SECOND, 200)] {
        record = same_add(setup, &record, &info(id, seconds), "within the limit");
    }
    same_add(setup, &record, &info(SECOND, 300), "a replacement is no new version");
    same_refusal(setup, &record, &info(THIRD, 300), "over the limit");
    let refused = drive_format(setup).with_version(&record, &info(THIRD, 300)).unwrap_err();
    assert!(matches!(refused.downcast_ref::<StorageError>(), Some(StorageError::MaxVersionsExceeded)));
    let none = settings(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::S3lite, -1);
    same_refusal(none, &[], &info(FIRST, 100), "a negative limit");
    let open = settings(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::S3lite, i64::MAX);
    let mut negative = info(FIRST, 100);
    negative.parts[0].size = -1;
    same_refusal(open, &[], &negative, "a negative part size");
    same_refusal(open, &[], &info("not-an-id", 100), "an id that is none");
    let mut directory = info(FIRST, 100);
    directory.data_dir = "not-a-directory".to_string();
    same_refusal(open, &[], &directory, "a data directory that is none");
}

#[test]
fn counts_and_indexes_wider_than_a_byte_are_written_and_read_as_the_server_does() {
    let open = settings(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::S3lite, i64::MAX);
    let mut wide = info(FIRST, 100);
    wide.erasure.data_blocks = 300;
    wide.erasure.parity_blocks = 256;
    wide.erasure.index = 400;
    wide.erasure.distribution = vec![1, 300, 2];
    let record = same_add(open, &[], &wide, "wide");
    let mut more = info(SECOND, 90);
    more.erasure.data_blocks = 256;
    more.erasure.parity_blocks = 1;
    let record = same_add(open, &record, &more, "a second one");
    let mut changed = info(FIRST, 100);
    changed.metadata.insert("x-amz-meta-b".to_string(), "1".to_string());
    let record = same_update(open, &record, &changed, "the metadata of a wide record");
    same_add(open, &record, &marker_info(THIRD, 300), "a marker beside wide ones");
    same_add(open, &record, &wide, "a wide one replaced");
}

#[test]
fn a_record_that_cannot_be_loaded_is_refused_and_never_replaced() {
    let open = settings(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(open);
    let fresh = format.with_version(&[], &info(FIRST, 100)).unwrap();
    for record in [&b"not a record"[..], &b"XL2 "[..], &fresh[..fresh.len() - 3]] {
        assert!(format.with_version(record, &info(FIRST, 100)).is_err());
    }
    let mut broken = fresh.clone();
    let last = broken.len() - 1;
    broken[last] ^= 0xff;
    let refused = format.with_version(&broken, &info(FIRST, 100)).unwrap_err();
    assert!(matches!(refused.downcast_ref::<StorageError>(), Some(StorageError::FileCorrupt)));
}

#[test]
fn a_version_the_readers_would_refuse_is_not_written() {
    let format = drive_format(settings(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::S3lite, i64::MAX));
    let words = "internal error: invalid version entry generated";
    let mut untimed = info(FIRST, 100);
    untimed.mod_time = Default::default();
    assert_eq!(format.with_version(&[], &untimed).unwrap_err().to_string(), words);
    let mut empty = info(FIRST, 100);
    empty.erasure.data_blocks = 0;
    assert_eq!(format.with_version(&[], &empty).unwrap_err().to_string(), words);
}
