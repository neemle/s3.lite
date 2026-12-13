use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{MetadataError, Version};
use xxhash_rust::xxh64::xxh64;

use super::support::{TIME, codec, container, journal, object, reason, wrap};

fn resealed(mut record: Vec<u8>) -> Vec<u8> {
    let length = u32::from_be_bytes(record[9..13].try_into().unwrap()) as usize;
    let crc = (xxh64(&record[13..13 + length], 0) as u32).to_be_bytes();
    record[14 + length..18 + length].copy_from_slice(&crc);
    record
}

fn changed(from: &[u8], to: &[u8]) -> MetadataError {
    let mut record = codec().encode(&journal(vec![wrap(object(1, TIME))])).unwrap();
    let at = record.windows(from.len()).position(|window| window == from).unwrap();
    record[at..at + to.len()].copy_from_slice(to);
    reason(&resealed(record))
}

fn marker_with(header: &[u8], body: &[u8]) -> Vec<u8> {
    let head = [&[3, 3, 1, 0xc4, header.len() as u8][..], header].concat();
    container(&[&head[..], &[0xc4, body.len() as u8], body].concat(), &[])
}

fn marker_with_body(body: &[u8]) -> MetadataError {
    let header = [&[0x97, 0xc4, 16][..], &[0; 16], &[1, 0xc4, 4, 0, 0, 0, 0, 2, 0, 0, 0]].concat();
    reason(&marker_with(&header, body))
}

#[test]
fn unknown_codes_are_invalid() {
    assert_eq!(
        changed(b"EcAlgo\x01", b"EcAlgo\x02"),
        MetadataError::Invalid("coding algorithm")
    );
    assert_eq!(
        changed(b"CSumAlgo\x01", b"CSumAlgo\x02"),
        MetadataError::Invalid("checksum algorithm")
    );
    assert_eq!(changed(b"EcM\x02", b"EcM\x00"), MetadataError::Invalid("shard counts"));
    assert_eq!(changed(b"EcM\x02", b"EcM\xff"), MetadataError::Invalid("shard counts"));
}

#[test]
fn a_missing_key_reads_as_zero_and_the_validity_rules_apply() {
    assert_eq!(
        changed(b"EcAlgo", b"EcAlgx"),
        MetadataError::Invalid("coding algorithm")
    );
    assert_eq!(changed(b"MTime", b"MTimx"), MetadataError::Invalid("modification time"));
    assert_eq!(changed(b"EcN", b"EcM"), MetadataError::Corrupt("duplicate key"));
    assert_eq!(
        marker_with_body(b"\x81\xa4Type\x02"),
        MetadataError::Invalid("modification time")
    );
    assert_eq!(
        marker_with_body(b"\x81\xa4Type\x03"),
        MetadataError::Corrupt("legacy object")
    );
    assert_eq!(
        marker_with_body(b"\x81\xa4Type\x01"),
        MetadataError::Invalid("coding algorithm")
    );
    assert_eq!(marker_with_body(b"\x80"), MetadataError::Corrupt("type"));
}

#[test]
fn a_header_that_contradicts_its_body_is_reported() {
    assert_eq!(changed(&[1, 2, 2, 2], &[2, 2, 2, 2]), MetadataError::Corrupt("header"));
    assert_eq!(changed(&[1, 2, 2, 2], &[1, 8, 2, 2]), MetadataError::Corrupt("flags"));
    assert_eq!(changed(&[1, 2, 2, 2], &[4, 2, 2, 2]), MetadataError::Corrupt("type"));
    assert_eq!(
        changed(b"\xa4Type\x01", b"\xa4Type\x04"),
        MetadataError::Corrupt("type")
    );
}

#[test]
fn the_header_counts_are_taken_as_stored() {
    let mut record = codec().encode(&journal(vec![wrap(object(1, TIME))])).unwrap();
    let at = record.windows(4).position(|window| window == [1, 2, 2, 2]).unwrap();
    record[at + 2..at + 4].copy_from_slice(&[0, 0]);
    let record = resealed(record);
    let read = codec().decode(&record).unwrap();
    assert!(matches!(read.versions[0].version, Version::Object(_)));
    assert_eq!((read.versions[0].shards.parity, read.versions[0].shards.data), (0, 0));
    assert_eq!(codec().encode(&read).unwrap(), record);
}

#[test]
fn a_header_of_another_length_than_its_version_says_is_corrupt() {
    for header in [&[0x95, 0, 0, 0, 0, 0][..], &[0x98, 0, 0, 0, 0, 0, 0, 0, 0]] {
        let refused = codec().decode(&marker_with(header, b"\x80")).unwrap_err();
        assert_eq!(refused, MetadataError::Corrupt("header"), "{header:?}");
    }
}

#[test]
fn a_body_that_is_not_one_whole_map_of_named_values_is_corrupt() {
    for (body, what) in [
        (&b"\xc3"[..], "value"),
        (b"\x81\xc3\x00", "value"),
        (b"\x81\xa4Type", "value"),
        (b"\x82\xa4Type\x02\xa4Type\x02", "duplicate key"),
        (b"\x80\x00", "trailing bytes"),
    ] {
        assert_eq!(marker_with_body(body), MetadataError::Corrupt(what), "{body:?}");
    }
}

#[test]
fn an_inline_key_of_another_type_ends_the_inline_section() {
    let read = codec()
        .decode(&container(&[3, 3, 0], &[1, 0x81, 0xc3, 0xc4, 0]))
        .unwrap();
    assert!(read.inline.is_empty());
}
