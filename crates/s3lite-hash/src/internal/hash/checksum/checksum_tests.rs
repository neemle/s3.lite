//! `Checksum`: the stored form of a checksum, its validity, and matching content against it.
use super::*;
use crate::internal::hash::checksum::constants::*;
use crate::internal::hash::errors::{is_checksum_mismatch, ChecksumMismatch};
use crate::internal::hash::checksum::checksum_from_bytes;

fn b64(raw: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(raw)
}

fn crc32_of(content: &[u8]) -> Checksum {
    crate::internal::hash::checksum::new_checksum_from_data(CHECKSUM_CRC32, content).expect("CRC32 has a hasher")
}

#[test]
fn a_plain_checksum_is_stored_as_its_type_then_its_digest() {
    let raw = vec![0xcb, 0xf4, 0x39, 0x26];
    let mut checksum = Checksum { type_: CHECKSUM_CRC32, encoded: b64(&raw), raw, want_parts: 0 };
    let stored = checksum.append_to(Vec::new(), None);
    assert_eq!(stored, vec![0x08, 0xcb, 0xf4, 0x39, 0x26], "uvarint(8) then the four digest bytes");
    assert_eq!(checksum.append_to(vec![0xaa], None), vec![0xaa, 0x08, 0xcb, 0xf4, 0x39, 0x26], "a second checksum is appended to what is already stored");
}

#[test]
fn the_type_is_serialized_before_the_trailing_flag_is_dropped() {
    let raw = vec![7u8; 32];
    let mut checksum = Checksum { type_: CHECKSUM_SHA256 | CHECKSUM_TRAILING, encoded: b64(&raw), raw, want_parts: 0 };
    let stored = checksum.append_to(Vec::new(), None);
    let mut expected = vec![0x03u8];
    expected.extend_from_slice(&[7u8; 32]);
    assert_eq!(stored, expected, "the uvarint is written before the flag is cleared, so it keeps the trailing bit");
    assert_eq!(checksum.type_, CHECKSUM_SHA256, "the flag is dropped from the checksum itself");
    let back = checksum_from_bytes(&stored).expect("the stored form reads back");
    assert!(back.type_.trailing(), "a round trip keeps a trailing checksum trailing");
}

#[test]
fn a_digest_of_the_wrong_length_is_not_stored_at_all() {
    let mut checksum = Checksum { type_: CHECKSUM_CRC32, encoded: "AAA=".into(), raw: vec![1, 2, 3], want_parts: 0 };
    assert_eq!(checksum.append_to(vec![0x5a], None), vec![0x5a], "nothing is appended for a broken digest");
}

#[test]
fn a_multipart_checksum_counts_the_part_bytes_it_was_given() {
    let raw = vec![0xcb, 0xf4, 0x39, 0x26];
    let mut checksum = Checksum { type_: CHECKSUM_CRC32 | CHECKSUM_MULTIPART, encoded: b64(&raw), raw, want_parts: 3 };
    let parts = vec![1u8, 2, 3, 4, 5, 6, 7, 8];
    let stored = checksum.append_to(Vec::new(), Some(&parts));
    assert_eq!(stored, vec![0x48, 0xcb, 0xf4, 0x39, 0x26, 0x02], "two four byte digests were given, so two are counted, and the digests are dropped because the type does not include them");
    assert_eq!(checksum_from_bytes(&stored).expect("it reads back").want_parts, 2, "the count is the one that was stored");
}

#[test]
fn a_multipart_checksum_that_includes_the_parts_counts_and_stores_them() {
    let raw = vec![0xcb, 0xf4, 0x39, 0x26];
    let mut checksum = Checksum { type_: CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART, encoded: b64(&raw), raw, want_parts: 1 };
    let parts = vec![1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    let stored = checksum.append_to(Vec::new(), Some(&parts));
    assert_eq!(&stored[..7], &[0xc8, 0x01, 0xcb, 0xf4, 0x39, 0x26, 0x03], "CRC32|MULTIPART|INCLUDESMP (a two byte uvarint), then three four byte digests counted, not the wanted one");
    assert_eq!(&stored[7..], &parts[..], "the part digests follow the count");
}

#[test]
fn part_bytes_that_are_not_whole_digests_are_dropped() {
    let raw = vec![0xcb, 0xf4, 0x39, 0x26];
    let mut checksum = Checksum { type_: CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART, encoded: b64(&raw), raw, want_parts: 0 };
    let stored = checksum.append_to(Vec::new(), Some(&[1, 2, 3]));
    assert_eq!(stored, vec![0xc8, 0x01, 0xcb, 0xf4, 0x39, 0x26, 0x00], "three bytes are not whole four byte digests, so no part is counted or stored");
}

#[test]
fn a_multipart_type_without_an_algorithm_stores_no_parts() {
    let mut checksum = Checksum { type_: CHECKSUM_MULTIPART, encoded: String::new(), raw: Vec::new(), want_parts: 2 };
    let stored = checksum.append_to(Vec::new(), Some(&[1, 2, 3, 4]));
    assert_eq!(stored, vec![0x40, 0x00], "there is no digest size to divide the part bytes by");
}

#[test]
fn valid_refuses_invalid_types_and_digests_of_the_wrong_length() {
    assert!(Checksum::default().valid(), "no checksum at all is valid");
    assert!(Checksum { type_: CHECKSUM_SHA256 | CHECKSUM_TRAILING, ..Default::default() }.valid(), "a trailing checksum has no value yet");
    assert!(!Checksum { type_: CHECKSUM_INVALID, ..Default::default() }.valid());
    assert!(!Checksum { type_: CHECKSUM_INVALID, encoded: "AAA=".into(), raw: vec![0; 4], ..Default::default() }.valid());
    assert!(!Checksum { type_: CHECKSUM_CRC32, encoded: String::new(), ..Default::default() }.valid(), "a non trailing checksum must carry a value");
    assert!(Checksum { type_: CHECKSUM_CRC32, encoded: "y/Q5Jg==".into(), raw: vec![0; 4], ..Default::default() }.valid());
    assert!(!Checksum { type_: CHECKSUM_CRC32, encoded: "AAA=".into(), raw: vec![0; 3], ..Default::default() }.valid(), "the digest must be four bytes");
}

#[test]
fn an_empty_checksum_value_matches_any_content() {
    let checksum = Checksum { type_: CHECKSUM_CRC32, ..Default::default() };
    checksum.matches(b"whatever", 0).expect("nothing was promised, so nothing can fail");
}

#[test]
fn content_that_hashes_to_the_stored_digest_matches() {
    crc32_of(b"hello world").matches(b"hello world", 0).expect("the same content hashes to the same digest");
}

#[test]
fn other_content_is_a_typed_checksum_mismatch_that_names_the_algorithm() {
    let error = crc32_of(b"hello").matches(b"goodbye", 0).expect_err("the digests differ");
    assert!(is_checksum_mismatch(&error), "the cause is a hash.ChecksumMismatch");
    let text = error.to_string();
    assert!(text.contains("Bad checksum: Want"), "{text}");
    assert!(text.contains("does not match calculated"), "{text}");
    let cause = s3lite_errkit::find::<_, ChecksumMismatch>(&error).expect("the typed cause");
    assert_eq!(cause.algorithm, "CRC32", "the algorithm is carried for the API error rendering");
    assert_eq!((cause.want.as_str(), cause.got.as_str()), ("NhCmhg==", "DY/YdA=="), "the stored value and the calculated one are named");
}

#[test]
fn a_different_part_count_is_reported_before_the_digest_is_compared() {
    let mut checksum = crc32_of(b"hello");
    checksum.want_parts = 2;
    let error = checksum.matches(b"hello", 3).expect_err("three parts were read, two were promised");
    let text = error.to_string();
    assert!(text.contains("-2 does not match calculated"), "the wanted count is kept: {text}");
    assert!(text.contains("-3"), "the read count is reported: {text}");
    checksum.matches(b"hello", 2).expect("the right count and the right digest pass");
}

#[test]
#[should_panic(expected = "nil hasher")]
fn a_checksum_of_an_algorithm_without_a_hasher_panics_when_it_is_matched() {
    let checksum = Checksum { type_: CHECKSUM_NONE, encoded: "AAA=".into(), raw: vec![0; 4], want_parts: 0 };
    let _ = checksum.matches(b"content", 0);
}

#[test]
fn as_map_gives_the_header_pair_of_a_valid_checksum() {
    let checksum = crc32_of(b"hello");
    let map = checksum.as_map().expect("a valid checksum has a map");
    assert_eq!(map.get("CRC32").expect("the algorithm entry"), &checksum.encoded);
    assert_eq!(map.get(crate::internal::headers::AMZ_CHECKSUM_TYPE).expect("the object type entry"), crate::internal::headers::AMZ_CHECKSUM_TYPE_FULL_OBJECT);

    let broken = Checksum { type_: CHECKSUM_CRC32, encoded: "AAA=".into(), raw: vec![0; 3], want_parts: 0 };
    assert!(broken.as_map().is_none(), "a digest of the wrong length has no headers");
}

#[test]
fn a_multipart_checksum_without_any_part_bytes_stores_the_count_it_promised() {
    let raw = vec![0xcb, 0xf4, 0x39, 0x26];
    let mut checksum = Checksum { type_: CHECKSUM_CRC32 | CHECKSUM_MULTIPART, encoded: b64(&raw), raw, want_parts: 3 };
    let stored = checksum.append_to(Vec::new(), None);
    assert_eq!(stored, vec![0x48, 0xcb, 0xf4, 0x39, 0x26, 0x03], "no part bytes were given, so the promised count is stored and no digest follows");
    assert_eq!(checksum_from_bytes(&stored).expect("it reads back").want_parts, 3, "the count survives the round trip");
}

#[test]
fn a_trailing_checksum_is_valid_before_its_value_arrives() {
    let trailing = Checksum { type_: CHECKSUM_CRC32 | CHECKSUM_TRAILING, encoded: b64(&[0xcb, 0xf4, 0x39, 0x26]), raw: Vec::new(), want_parts: 0 };
    assert!(trailing.valid(), "a trailing checksum carries its value only when the trailer arrives, so an empty digest is fine");
    assert!(Checksum { type_: CHECKSUM_CRC32, encoded: b64(&[0xcb, 0xf4, 0x39, 0x26]), raw: Vec::new(), want_parts: 0 }.valid() == false, "a non-trailing checksum without a digest is not valid");
}