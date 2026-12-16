//! The block format: what the encoder writes is read back, and every form of a block that the decoder knows.

use s3lite_s2::{decode_value, encode_value};

/// Bytes without repetitions, the same on every run.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let step = |_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 24) as u8
    };
    (0..length).map(step).collect()
}

fn round_trip(data: &[u8]) -> usize {
    let encoded = encode_value(data);
    assert!(decode_value(&encoded).expect("decoded") == data, "{} bytes", data.len());
    encoded.len()
}

#[test]
fn what_is_encoded_is_decoded() {
    for length in [0, 1, 16, 59, 61, 300, 70_000] {
        round_trip(&noise(length));
    }
    // beyond the largest block a value is stored as one literal, with a longer length from 16 MiB on
    for length in [(4 << 20) + 1, (16 << 20) + 1] {
        assert!(round_trip(&noise(length)) > length);
    }
    let text = b"a line that is repeated again and again. ".repeat(5000);
    assert!(round_trip(&text) < text.len() / 10);
}

#[test]
fn matches_far_back_are_copied() {
    let part = noise(80_000);
    let twice = [part.as_slice(), part.as_slice()].concat();
    assert!(round_trip(&twice) < 81_000);
    for matched in [8, 40, 64, 66, 70, 200] {
        let data = [&part[..70_000], &part[..matched], &noise(100_000)[90_000..]].concat();
        round_trip(&data);
    }
}

/// The decoded length followed by the tags of a block.
fn block(length: u8, tags: &[u8]) -> Vec<u8> {
    let mut bytes = vec![length];
    bytes.extend_from_slice(tags);
    bytes
}

const AB: [u8; 3] = [1 << 2, b'a', b'b'];

/// What a copy of the offset two repeats after `ab`.
fn alternating(length: usize) -> Vec<u8> {
    b"ab".iter().copied().cycle().take(length).collect()
}

#[test]
fn every_form_of_a_tag_is_read() {
    let read = |length: u8, tags: &[u8]| decode_value(&block(length, tags)).expect("decoded");
    // a literal whose length takes one more byte
    assert_eq!(read(3, &[60 << 2, 2, b'x', b'y', b'z']), b"xyz");
    let with = |tags: &[u8]| [AB.as_slice(), tags].concat();
    // copies with offsets of one, two and four bytes
    assert_eq!(read(6, &with(&[1, 2])), b"ababab");
    assert_eq!(read(5, &with(&[(2 << 2) | 2, 2, 0])), b"ababa");
    assert_eq!(read(4, &with(&[(1 << 2) | 3, 2, 0, 0, 0])), b"abab");
    // an overlapping copy
    assert_eq!(read(6, &with(&[(3 << 2) | 2, 1, 0])), b"abbbbb");
    // a repeat of the last offset, its length in the tag or in the bytes after it
    let after_copy = |repeat: &[u8]| with(&[&[1, 2][..], repeat].concat());
    assert_eq!(read(10, &after_copy(&[1, 0])), alternating(10));
    assert_eq!(read(15, &after_copy(&[(5 << 2) | 1, 0, 1])), alternating(15));
    let longer = decode_value(&[&[0x8c, 0x02][..], &after_copy(&[(6 << 2) | 1, 0, 2, 0])].concat());
    assert_eq!(longer.expect("decoded"), alternating(268));
    let longest = decode_value(&[&[0x8a, 0x80, 0x04][..], &after_copy(&[(7 << 2) | 1, 0, 0, 0, 0])].concat());
    assert_eq!(longest.expect("decoded"), alternating(65_546));
}

#[test]
fn a_damaged_block_is_refused() {
    let bad: [&[u8]; 12] = [
        &[],
        &[0x80; 11],
        &[2, 1 << 2, b'a'],
        &[1, 1 << 2, b'a', b'b'],
        &[2, 61 << 2, 1],
        &[4, 1, 0],
        &[4, 0, b'a', 1, 2],
        &[2, 0, b'a', 1, 1],
        &[4, 0, b'a', 2, 1],
        &[4, 0, b'a', 1],
        &[9, 0, b'a'],
        &[4, 0, b'a', (5 << 2) | 1, 0],
    ];
    for bytes in bad {
        let refused = decode_value(bytes).expect_err("damaged");
        assert_eq!(refused.to_string(), "s2: corrupt input", "{bytes:?}");
    }
    let huge = decode_value(&[0x80, 0x80, 0x80, 0x80, 0x10]).expect_err("too large");
    assert_eq!(huge.to_string(), "s2: decoded block is too large");
}
