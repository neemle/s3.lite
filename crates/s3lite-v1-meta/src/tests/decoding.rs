use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::MetadataError;
use xxhash_rust::xxh64::xxh64;

use super::support::{codec, container, journal, object, wrap, TIME};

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
    codec().decode(&resealed(record)).unwrap_err()
}

#[test]
fn unknown_codes_are_invalid() {
    assert_eq!(changed(b"EcAlgo\x01", b"EcAlgo\x02"), MetadataError::Invalid("coding algorithm"));
    assert_eq!(changed(b"CSumAlgo\x01", b"CSumAlgo\x02"), MetadataError::Invalid("checksum algorithm"));
    assert_eq!(changed(b"EcM\x02", b"EcM\x00"), MetadataError::Invalid("shard counts"));
}

#[test]
fn unexpected_keys_and_types_are_corrupt() {
    assert_eq!(changed(b"EcDist", b"EcDisx"), MetadataError::Corrupt("unknown key"));
    assert_eq!(changed(b"EcN", b"EcM"), MetadataError::Corrupt("duplicate key"));
}

#[test]
fn a_header_that_contradicts_its_body_is_corrupt() {
    let header_end = [0x01, 0x02, 0x02, 0x02];
    for (to, what) in [([2, 2, 2, 2], "header"), ([1, 8, 2, 2], "flags"), ([1, 2, 1, 2], "header")] {
        assert_eq!(changed(&header_end, &to), MetadataError::Corrupt(what), "{to:?}");
    }
    assert_eq!(changed(b"\xa4Type\x01", b"\xa4Type\x04"), MetadataError::Corrupt("type"));
}

fn marker_with_body(body: &[u8]) -> MetadataError {
    let header = [&[0x97, 0xc4, 16][..], &[0; 16], &[1, 0xc4, 4, 0, 0, 0, 0, 2, 0, 0, 0]].concat();
    let lengths = (header.len() as u8, body.len() as u8);
    let block = [&[3, 3, 1, 0xc4, lengths.0][..], &header, &[0xc4, lengths.1], body].concat();
    codec().decode(&container(&block, &[])).unwrap_err()
}

#[test]
fn absent_keys_are_corrupt() {
    let empty_marker = b"\x83\xa4Type\x02\xa6DelObj\x80\xa1v\x00";
    assert_eq!(marker_with_body(empty_marker), MetadataError::Corrupt("missing key"));
    assert_eq!(marker_with_body(b"\x81\xa4Type\x02"), MetadataError::Corrupt("missing key"));
    assert_eq!(marker_with_body(b"\x80"), MetadataError::Corrupt("missing key"));
}
