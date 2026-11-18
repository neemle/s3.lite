//! Hand-built blocks: every element form of the block format decodes, every malformed block is an error.
use crate as s2;
use crate::format::{append_uvarint, append_varint, read_uvarint, read_varint};

fn uvarint(value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    append_uvarint(&mut bytes, value);
    bytes
}

/// A block: the decoded length, then the elements.
fn block(decoded_length: u64, elements: &[&[u8]]) -> Vec<u8> {
    let mut bytes = uvarint(decoded_length);
    for element in elements {
        bytes.extend_from_slice(element);
    }
    bytes
}

/// Appends `length` bytes copied from `offset` bytes back (what a copy element means).
fn model_copy(decoded: &mut Vec<u8>, offset: usize, length: usize) {
    for _ in 0..length {
        decoded.push(decoded[decoded.len() - offset]);
    }
}

fn message(bytes: &[u8]) -> String {
    s2::decode_value(bytes).unwrap_err().to_string()
}

#[test]
fn every_element_form_decodes() {
    let mut expected = b"abcdefgh".to_vec();
    let mut elements: Vec<Vec<u8>> = vec![[&[7u8 << 2][..], &b"abcdefgh"[..]].concat()];
    // copy with a 1 byte offset (tag 1): length code 0 is 4 bytes
    elements.push(vec![0x01, 8]);
    model_copy(&mut expected, 8, 4);
    // copy with a 2 byte offset (tag 2): length (tag >> 2) + 1
    elements.push(vec![(4 << 2) | 2, 12, 0]);
    model_copy(&mut expected, 12, 5);
    // copy with a 4 byte offset (tag 3)
    elements.push(vec![(2 << 2) | 3, 17, 0, 0, 0]);
    model_copy(&mut expected, 17, 3);
    // repeat codes (a tag 1 copy with offset 0) reuse the last offset (17): lengths 4 to 8, then the extended ones
    elements.push(vec![(1 << 2) | 1, 0]);
    model_copy(&mut expected, 17, 5);
    elements.push(vec![(5 << 2) | 1, 0, 0]);
    model_copy(&mut expected, 17, 8);
    elements.push(vec![(6 << 2) | 1, 0, 4, 0]);
    model_copy(&mut expected, 17, 264);
    elements.push(vec![(7 << 2) | 1, 0, 1, 0, 0]);
    model_copy(&mut expected, 17, 65541);
    // a 1 byte offset copy with offset bits in the tag: offset 300
    elements.push(vec![(2 << 2) | 1 | (1 << 5), 44]);
    model_copy(&mut expected, 300, 6);
    let element_slices: Vec<&[u8]> = elements.iter().map(Vec::as_slice).collect();
    let encoded = block(expected.len() as u64, &element_slices);
    assert_eq!(s2::decode_value(&encoded).unwrap(), expected);
    assert_eq!(crate::block::decoded_len(&encoded).unwrap(), (expected.len(), uvarint(expected.len() as u64).len()));
}

#[test]
fn literals_with_extended_lengths_decode() {
    for length in [60usize, 300, 70_000, 1 << 24] {
        let plain: Vec<u8> = (0..length).map(|index| (index % 251) as u8).collect();
        let mut encoded = uvarint(length as u64);
        let extra = length - 1;
        let bytes = if length <= 256 { 1 } else if length <= 1 << 16 { 2 } else if length <= 1 << 24 { 3 } else { 4 };
        encoded.push(((59 + bytes) << 2) as u8);
        encoded.extend_from_slice(&extra.to_le_bytes()[..bytes]);
        encoded.extend_from_slice(&plain);
        assert_eq!(s2::decode_value(&encoded).unwrap(), plain, "literal of {length}");
    }
    let plain = vec![9u8; (1 << 24) + 1];
    let mut encoded = uvarint(plain.len() as u64);
    encoded.push(63 << 2);
    encoded.extend_from_slice(&((plain.len() - 1) as u32).to_le_bytes());
    encoded.extend_from_slice(&plain);
    assert_eq!(s2::decode_value(&encoded).unwrap(), plain, "a 4 byte literal length");
}

#[test]
fn malformed_blocks_are_corrupt() {
    let corrupt = "s2: corrupt input";
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty input", vec![]),
        ("a cut length varint", vec![0x80]),
        ("literal longer than the input", block(4, &[&[3 << 2, b'a', b'b']])),
        ("literal longer than the decoded length", block(2, &[&[3 << 2, b'a', b'b', b'c', b'd']])),
        ("a cut literal length", block(100, &[&[60 << 2]])),
        ("a repeat before any copy", block(8, &[&[3 << 2, b'a', b'b', b'c', b'd'], &[0x01, 0]])),
        ("a copy from before the start", block(8, &[&[3 << 2, b'a', b'b', b'c', b'd'], &[0x01, 9]])),
        ("a copy past the decoded length", block(5, &[&[3 << 2, b'a', b'b', b'c', b'd'], &[0x01, 4]])),
        ("a cut 1 byte offset", block(8, &[&[3 << 2, b'a', b'b', b'c', b'd'], &[0x01]])),
        ("a cut 2 byte offset", block(8, &[&[3 << 2, b'a', b'b', b'c', b'd'], &[0x02, 1]])),
        ("a cut 4 byte offset", block(8, &[&[3 << 2, b'a', b'b', b'c', b'd'], &[0x03, 1, 0, 0]])),
        ("a cut repeat length", block(100, &[&[3 << 2, b'a', b'b', b'c', b'd'], &[0x01, 4], &[(5 << 2) | 1, 0]])),
        ("fewer bytes than announced", block(10, &[&[3 << 2, b'a', b'b', b'c', b'd']])),
    ];
    for (name, bytes) in cases {
        assert_eq!(message(&bytes), corrupt, "{name}");
    }
    assert_eq!(message(&uvarint((1 << 31) + 1)), "s2: decoded block is too large");
}

#[test]
fn varints_round_trip_and_overlong_ones_are_rejected() {
    for value in [0u64, 1, 127, 128, 300, u32::MAX as u64, u64::MAX] {
        let bytes = uvarint(value);
        assert_eq!(read_uvarint(&bytes), Some((value, bytes.len())));
    }
    for value in [0i64, 1, -1, 63, -64, 1 << 40, -(1 << 40), i64::MAX, i64::MIN] {
        let mut bytes = Vec::new();
        append_varint(&mut bytes, value);
        assert_eq!(read_varint(&bytes), Some((value, bytes.len())), "{value}");
    }
    assert_eq!(read_uvarint(&[0x80, 0x80]), None, "cut off");
    assert_eq!(read_uvarint(&[0xff; 11]), None, "longer than 10 bytes");
    assert_eq!(read_varint(&[0x80]), None);
}

#[test]
fn input_beyond_the_block_size_is_one_literal() {
    let plain = vec![7u8; (4 << 20) + 1];
    let encoded = s2::encode_value(&plain);
    assert!(encoded.len() > plain.len(), "stored, not searched for matches");
    assert_eq!(s2::decode_value(&encoded).unwrap(), plain);
    assert!(s2::encode_value(&plain[..4 << 20]).len() < 1000, "up to the block size it is compressed");
    assert_eq!(s2::encode_value(&[]), vec![0]);
}
