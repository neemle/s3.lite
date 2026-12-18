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
fn another_major_version_is_refused_and_a_later_minor_one_is_read() {
    let mut record = container(&[3, 3, 0], &[]);
    record[6] = 4;
    assert!(codec().decode(&record).unwrap().versions.is_empty());
    record[4] = 2;
    assert_eq!(error_of(&record), MetadataError::NewerForm);
    record[4] = 0;
    assert_eq!(error_of(&record), MetadataError::OlderForm);
}

#[test]
fn block_versions_above_three_and_header_version_zero_are_refused() {
    assert_eq!(error_of(&container(&[4, 3, 0], &[])), MetadataError::NewerForm);
    assert_eq!(error_of(&container(&[3, 4, 0], &[])), MetadataError::NewerForm);
    assert_eq!(error_of(&container(&[0, 3, 0], &[])), MetadataError::OlderForm);
    for block in [[1, 0, 0], [2, 1, 0], [3, 2, 0]] {
        assert!(codec().decode(&container(&block, &[])).is_ok(), "{block:?}");
    }
}

#[test]
fn framing_is_read_by_value() {
    let example = from_hex("584c322001000300c600000003030300cf00000000dcb4e77c");
    assert!(codec().decode(&example).unwrap().versions.is_empty());
    let narrow = from_hex("584c322001000300c403030300cf00000000dcb4e77c");
    assert!(codec().decode(&narrow).unwrap().versions.is_empty());
    let block = [0xcc, 3, 0xd0, 3, 0xd0, 0];
    assert!(codec().decode(&container(&block, &[])).unwrap().versions.is_empty());
}

#[test]
fn damage_is_detected() {
    let record = codec().encode(&journal(vec![marker(1, TIME)])).unwrap();
    for length in 8..record.len() {
        let refused = error_of(&record[..length]);
        assert!(matches!(refused, MetadataError::Corrupt(_) | MetadataError::Refused(_)), "length {length}");
    }
    let mut flipped = record.clone();
    flipped[20] ^= 1;
    assert_eq!(error_of(&flipped), MetadataError::Corrupt("checksum"));
    let mut marker_byte = record.clone();
    marker_byte[8] = 0xc0;
    assert_eq!(error_of(&marker_byte), MetadataError::Corrupt("length"));
}

#[test]
fn impossible_counts_are_corrupt() {
    for block in [&[3, 3, 5][..], &[3, 3, 0xff], &[3, 3], &[0xa1, b'x']] {
        let refused = error_of(&container(block, &[]));
        assert!(matches!(refused, MetadataError::Corrupt(_)), "{block:?}");
    }
    let huge = [3, 3, 0xd3, 0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
    assert!(matches!(error_of(&container(&huge, &[])), MetadataError::Corrupt(_)));
}

#[test]
fn bytes_after_the_declared_versions_are_not_read() {
    let decoded = codec().decode(&container(&[3, 3, 0, 0], &[])).unwrap();
    assert!(decoded.versions.is_empty());
    assert_eq!(codec().encode(&decoded).unwrap(), container(&[3, 3, 0], &[]));
}

#[test]
fn a_checksum_that_is_not_an_integer_is_refused_with_the_words_of_the_reader() {
    let mut record = container(&[3, 3, 0], &[]);
    let at = record.len() - 5;
    record[at] = 0xc0;
    assert!(matches!(error_of(&record), MetadataError::Refused(_)));
}
