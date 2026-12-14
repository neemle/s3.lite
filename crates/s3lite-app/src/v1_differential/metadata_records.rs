//! The version record: how the server reads and rewrites `xl.meta` against `MetadataFormat`. Records of the forms
//! before the indexed one (`xl.json` among them) are the current reader's and are not asked of the crate.

use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{ChecksumInfo, ErasureInfo, FileInfo, ObjectPartInfo, XlMetaV2};
use s3lite_types::reloc::erasure::HIGHWAY_HASH256_S;
use s3lite_v1_meta::{V1MetadataFormat, V1Naming};
use std::collections::HashMap;

const SAMPLES: [(&str, &str); 19] = [
    (
        "multipart",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/multipart.hex"),
    ),
    (
        "zero_length",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/zero_length.hex"),
    ),
    (
        "non_utf8_metadata",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/non_utf8_metadata.hex"),
    ),
    (
        "part_files",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/part_files.hex"),
    ),
    (
        "encrypted_inline",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/encrypted_inline.hex"),
    ),
    (
        "unfinished_upload",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/unfinished_upload.hex"),
    ),
    (
        "versions_with_delete_marker",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/versions_with_delete_marker.hex"),
    ),
    (
        "after_a_removal",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/after_a_removal.hex"),
    ),
    (
        "container_one_two",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/container_one_two.hex"),
    ),
    (
        "drive_1_header_two",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/drive_1_header_two.hex"),
    ),
    (
        "inline_null_version",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/inline_null_version.hex"),
    ),
    (
        "inline_single",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/inline_single.hex"),
    ),
    (
        "legacy_entry",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/legacy_entry.hex"),
    ),
    (
        "marker_body_absent",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/marker_body_absent.hex"),
    ),
    (
        "marker_body_empty",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/marker_body_empty.hex"),
    ),
    (
        "marker_body_filled",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/marker_body_filled.hex"),
    ),
    (
        "marker_only",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/marker_only.hex"),
    ),
    (
        "null_and_versioned",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/null_and_versioned.hex"),
    ),
    (
        "three_versions",
        include_str!("../../../s3lite-v1-meta/tests/fixtures/three_versions.hex"),
    ),
];

fn crate_format() -> V1MetadataFormat {
    let naming = V1Naming::new("x-s3lite-internal-", Vec::new());
    V1MetadataFormat::new(naming, 1000, || 1_800_000_000_000_000_000)
}

/// What the server writes back for a record it reads.
fn old_rewrite(record: &[u8]) -> Option<Vec<u8>> {
    let mut meta = XlMetaV2::default();
    meta.load_or_convert(record).ok()?;
    meta.append_to(Vec::new()).ok()
}

fn new_rewrite(record: &[u8]) -> Option<Vec<u8>> {
    let format = crate_format();
    let journal = format.decode(record).ok()?;
    format.encode(&journal).ok()
}

fn from_hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.trim().bytes().collect();
    let digit = |byte: u8| (byte as char).to_digit(16).unwrap() as u8;
    digits.chunks(2).map(|two| digit(two[0]) << 4 | digit(two[1])).collect()
}

fn verdict(old: &Option<Vec<u8>>, new: &Option<Vec<u8>>) -> Option<&'static str> {
    match (old, new) {
        (Some(_), None) => Some("only the server reads it"),
        (None, Some(_)) => Some("only the crate reads it"),
        (Some(old), Some(new)) if old != new => Some("rewritten differently"),
        _ => None,
    }
}

#[test]
fn both_read_and_rewrite_the_stored_samples_alike() {
    let differing = |(name, text): &(&str, &str)| {
        let record = from_hex(text);
        let found = verdict(&old_rewrite(&record), &new_rewrite(&record));
        found.map(|what| format!("{name}: {what}"))
    };
    let found: Vec<_> = SAMPLES.iter().filter_map(differing).collect();
    assert_eq!(found, Vec::<String>::new());
}

fn part(seconds: i64) -> ObjectPartInfo {
    ObjectPartInfo {
        number: 1,
        size: 10,
        actual_size: 10,
        mod_time: Timestamp::from_secs_nanos(seconds, 0),
        ..Default::default()
    }
}

fn erasure() -> ErasureInfo {
    let checksum = ChecksumInfo {
        part_number: 1,
        algorithm: HIGHWAY_HASH256_S,
        hash: Vec::new(),
    };
    ErasureInfo {
        algorithm: "ReedSolomon".into(),
        data_blocks: 2,
        parity_blocks: 2,
        block_size: 1 << 20,
        index: 1,
        distribution: vec![1, 2, 3, 4],
        checksums: vec![checksum],
    }
}

fn object(version: &str, data_dir: &str, seconds: i64) -> FileInfo {
    FileInfo {
        volume: "bucket".into(),
        name: "object".into(),
        version_id: version.into(),
        data_dir: data_dir.into(),
        mod_time: Timestamp::from_secs_nanos(seconds, 0),
        size: 10,
        metadata: HashMap::from([("etag".to_string(), "abc".to_string())]),
        parts: vec![part(seconds)],
        erasure: erasure(),
        ..Default::default()
    }
}

/// A record the server writes: two versions of an object and a delete marker over them.
fn written_by_the_server() -> Vec<u8> {
    let mut meta = XlMetaV2::default();
    let old = object("11111111-1111-4111-8111-111111111111", "22222222-2222-4222-8222-222222222222", 1_000);
    let new = object("33333333-3333-4333-8333-333333333333", "44444444-4444-4444-8444-444444444444", 2_000);
    let marker = FileInfo {
        version_id: "55555555-5555-4555-8555-555555555555".into(),
        mod_time: Timestamp::from_secs_nanos(3_000, 0),
        deleted: true,
        ..Default::default()
    };
    for version in [old, new, marker] {
        meta.add_version(version).unwrap();
    }
    meta.append_to(Vec::new()).unwrap()
}

#[test]
fn both_read_and_rewrite_a_record_of_the_server_alike() {
    let record = written_by_the_server();
    assert_eq!(verdict(&old_rewrite(&record), &new_rewrite(&record)), None);
}

/// The record cut at every length and with one bit changed in every byte, each with where it was damaged.
fn damaged(record: &[u8]) -> impl Iterator<Item = (String, Vec<u8>)> + '_ {
    let cut = (0..record.len()).map(|length| (format!("cut at {length}"), record[..length].to_vec()));
    let flipped = (0..record.len()).map(|at| {
        let mut changed = record.to_vec();
        changed[at] ^= 1;
        (format!("bit changed at {at}"), changed)
    });
    cut.chain(flipped)
}

#[test]
fn both_judge_a_damaged_record_alike() {
    let record = written_by_the_server();
    let differing = |(case, bytes): (String, Vec<u8>)| {
        let found = verdict(&old_rewrite(&bytes), &new_rewrite(&bytes));
        found.map(|what| format!("{case}: {what}"))
    };
    let found: Vec<_> = damaged(&record).filter_map(differing).collect();
    let shown: Vec<_> = found.iter().take(20).collect();
    assert!(found.is_empty(), "{} of {} damaged records: {shown:?}", found.len(), 2 * record.len());
}
