use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::MetadataError;

use super::support::{TIME, codec, container, from_hex, journal, marker};

fn error_of(record: &[u8]) -> MetadataError {
    codec().decode(record).unwrap_err()
}

#[test]
fn an_empty_journal_is_readable() {
    let decoded = codec().decode(&container(&[3, 3, 0], &[])).unwrap();
    assert!(decoded.versions.is_empty() && decoded.inline.is_empty());
    assert_eq!(codec().encode(&decoded).unwrap(), container(&[3, 3, 0], &[]));
}

#[test]
fn other_files_are_not_records() {
    assert_eq!(error_of(b""), MetadataError::Unrecognized);
    assert_eq!(error_of(b"{\"version\":\"1.0.1\"}"), MetadataError::Unrecognized);
    assert_eq!(error_of(b"XL2 \x01"), MetadataError::Unrecognized);
}

#[test]
fn container_versions_are_told_apart() {
    let mut record = container(&[3, 3, 0], &[]);
    record[6] = 2;
    assert_eq!(error_of(&record), MetadataError::OlderForm);
    record[6] = 4;
    assert_eq!(error_of(&record), MetadataError::NewerForm);
    record[6] = 3;
    record[4] = 2;
    assert_eq!(error_of(&record), MetadataError::NewerForm);
    record[4] = 0;
    assert_eq!(error_of(&record), MetadataError::OlderForm);
    assert_eq!(error_of(b"XL2 1   \x81\xa8Versions\x90"), MetadataError::OlderForm);
}

#[test]
fn stored_older_records_are_refused() {
    let older = include_bytes!("../../../../tests/fixtures/reference_golden/cmd/testdata/xl.meta");
    assert_eq!(error_of(older), MetadataError::OlderForm);
    let older_block = include_bytes!(concat!(
        "../../../../tests/fixtures/reference_golden/buildscripts/cicd-corpus/",
        "disk2/bucket/testobj/xl.meta"
    ));
    assert_eq!(error_of(older_block), MetadataError::OlderForm);
}

#[test]
fn metadata_versions_above_and_below_three_are_refused() {
    assert_eq!(error_of(&container(&[4, 3, 0], &[])), MetadataError::NewerForm);
    assert_eq!(error_of(&container(&[3, 4, 0], &[])), MetadataError::NewerForm);
    assert_eq!(error_of(&container(&[2, 3, 0], &[])), MetadataError::OlderForm);
    assert_eq!(error_of(&container(&[3, 2, 0], &[])), MetadataError::OlderForm);
}

#[test]
fn damage_is_detected() {
    let record = codec().encode(&journal(vec![marker(1, TIME)])).unwrap();
    for length in 8..record.len() {
        assert!(
            matches!(error_of(&record[..length]), MetadataError::Corrupt(_)),
            "length {length}"
        );
    }
    let mut flipped = record.clone();
    flipped[20] ^= 1;
    assert_eq!(error_of(&flipped), MetadataError::Corrupt("checksum"));
    let mut marker_byte = record.clone();
    marker_byte[8] = 0xc5;
    assert_eq!(error_of(&marker_byte), MetadataError::Corrupt("length"));
}

#[test]
fn impossible_counts_and_leftovers_are_corrupt() {
    for block in [&[3, 3, 5][..], &[3, 3, 0xff], &[3, 3, 0, 0], &[3, 3], &[0xa1, b'x']] {
        assert!(
            matches!(error_of(&container(block, &[])), MetadataError::Corrupt(_)),
            "{block:?}"
        );
    }
    let huge = [3, 3, 0xd3, 0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
    assert!(matches!(error_of(&container(&huge, &[])), MetadataError::Corrupt(_)));
}

#[test]
fn the_wrong_checksum_marker_is_corrupt() {
    let mut record = container(&[3, 3, 0], &[]);
    let at = record.len() - 5;
    record[at] = 0xcd;
    assert_eq!(error_of(&record), MetadataError::Corrupt("checksum"));
}

#[test]
fn hex_helper_reads_pairs() {
    assert_eq!(from_hex("00ff10\n"), vec![0, 255, 16]);
}
