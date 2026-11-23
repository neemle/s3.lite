//! The stored (binary) checksum forms read back from xl.meta, including damaged ones, and the flag combinations of the
//! request headers.
use crate::common::{DIGITS, DIGITS_CRC32C_B64, DIGITS_CRC32_B64, DIGITS_CRC64NVME_B64, headers};
use s3lite_hash::internal::hash::{
    CHECKSUM_CRC32, CHECKSUM_CRC64_NVME, CHECKSUM_FULL_OBJECT, CHECKSUM_INCLUDES_MULTIPART,
    CHECKSUM_INVALID, CHECKSUM_MULTIPART, CHECKSUM_NONE, CHECKSUM_SHA1, CHECKSUM_SHA256,
    CHECKSUM_TRAILING, Checksum, ChecksumType, Result, binary_put_uvarint, binary_uvarint,
    checksum, checksum_from_bytes, get_content_checksum, new_checksum_from_data, new_checksum_type,
    read_check_sums, read_part_check_sums,
};
use base64::Engine as _;

/// One stored checksum: the type as a varint, the digest and whatever follows (counts, part digests).
fn stored(kind: ChecksumType, raw: &[u8], tail: &[u8]) -> Vec<u8> {
    let mut out = varint(u64::from(kind.0));
    out.extend_from_slice(raw);
    out.extend_from_slice(tail);
    out
}

fn varint(value: u64) -> Vec<u8> {
    let mut buffer = [0u8; 10];
    let n = binary_put_uvarint(&mut buffer, value);
    buffer[..n].to_vec()
}

const OVERLONG: [u8; 11] = [0xff; 11];
const DIGEST: [u8; 4] = [1, 2, 3, 4];
const MULTIPART: ChecksumType = ChecksumType(CHECKSUM_CRC32.0 | CHECKSUM_MULTIPART.0);
const WITH_PARTS: ChecksumType = ChecksumType(CHECKSUM_CRC32.0 | CHECKSUM_MULTIPART.0 | CHECKSUM_INCLUDES_MULTIPART.0);

#[test]
fn stored_checksums_that_stop_early_read_as_nothing() {
    assert_eq!(read_check_sums(&OVERLONG, 0), (None, false), "the type does not even parse");
    assert_eq!(read_check_sums(&[0], 0), (None, false), "no such type");
    assert_eq!(read_check_sums(&stored(CHECKSUM_CRC32, &DIGEST[..2], &[]), 0), (None, false), "the digest is cut");
    assert_eq!(read_check_sums(&stored(MULTIPART, &DIGEST, &OVERLONG), 0), (None, true), "the part count does not parse");
    let too_many = stored(WITH_PARTS, &DIGEST, &[varint(5), vec![9; 4]].concat());
    assert_eq!(read_check_sums(&too_many, 1), (None, true), "five part digests announced, one present");

    assert!(read_part_check_sums(&OVERLONG).is_empty());
    assert!(read_part_check_sums(&[0]).is_empty());
    assert!(read_part_check_sums(&stored(CHECKSUM_CRC32, &DIGEST[..1], &[])).is_empty());
    assert!(read_part_check_sums(&stored(MULTIPART, &DIGEST, &[])).is_empty(), "no count after the digest");
    assert!(read_part_check_sums(&stored(MULTIPART, &DIGEST, &[2])).is_empty(), "no part digests are kept for a plain multipart");

    assert!(checksum_from_bytes(&[0]).is_none());
    assert!(checksum_from_bytes(&stored(MULTIPART, &DIGEST, &[])).is_none(), "multipart without a count");
    assert!(checksum_from_bytes(&stored(WITH_PARTS, &DIGEST, &[varint(5), vec![9; 4]].concat())).is_none());
}

#[test]
fn full_object_multipart_checksums_carry_no_part_count_suffix() {
    let full = ChecksumType(MULTIPART.0 | CHECKSUM_FULL_OBJECT.0);
    let (map, is_multipart) = read_check_sums(&stored(full, &DIGEST, &[2]), 0);
    assert!(is_multipart);
    let map = map.unwrap();
    assert_eq!(map["CRC32"], "AQIDBA==");
    assert_eq!(map["x-amz-checksum-type"], "FULL_OBJECT");
}

#[test]
fn part_selection_follows_the_stored_layout() {
    let digests = [[1u8; 4], [2; 4]].concat();
    let with_parts = stored(WITH_PARTS, &DIGEST, &[varint(2), digests].concat());
    assert_eq!(read_check_sums(&with_parts, 0).0.unwrap()["CRC32"], "AQIDBA==-2", "part 0 asks for the whole object");
    assert_eq!(read_check_sums(&with_parts, 1).0.unwrap()["CRC32"], "AQEBAQ==");
    assert_eq!(read_check_sums(&with_parts, 3).0, None, "past the last part");

    let plain = stored(CHECKSUM_CRC32, &DIGEST, &[]);
    assert_eq!(read_check_sums(&plain, 1).0.unwrap()["CRC32"], "AQIDBA==", "a plain checksum is part one");
    assert_eq!(read_check_sums(&plain, 2).0, None, "and nothing else");
}

#[test]
fn part_digests_of_several_stored_checksums_are_merged_by_part() {
    let first = stored(WITH_PARTS, &DIGEST, &[varint(1), vec![5; 4]].concat());
    let second = stored(WITH_PARTS, &DIGEST, &[varint(2), vec![6; 8]].concat());
    let all = read_part_check_sums(&[first, second].concat());
    assert_eq!(all.len(), 2);
    assert!(all[1].as_ref().is_some_and(|part| part["CRC32"] == "BgYGBg=="));
}

#[test]
fn a_trailing_checksum_is_stored_without_losing_its_digest() {
    let mut checksum = Checksum { type_: CHECKSUM_CRC32 | CHECKSUM_TRAILING, raw: DIGEST.to_vec(), encoded: "AQIDBA==".into(), want_parts: 0 };
    let bytes = checksum.append_to(vec![], None);
    assert_eq!(bytes, [9, 1, 2, 3, 4]);
    assert_eq!(checksum.type_, CHECKSUM_CRC32, "serializing clears the trailing flag of the value");
}

#[test]
fn a_multipart_checksum_without_an_algorithm_stores_no_parts() {
    let mut checksum = Checksum { type_: CHECKSUM_MULTIPART, ..Default::default() };
    assert_eq!(checksum.append_to(vec![], Some(&[1, 2, 3, 4])), [64, 0]);
}

#[test]
fn the_empty_checksum_is_valid_and_matches_everything() {
    let none = Checksum::default();
    assert!(none.valid());
    assert!(none.matches(b"anything", 7).is_ok());
}

#[test]
fn a_checksum_of_combined_algorithms_cannot_be_merged() {
    let mut combined = Checksum { type_: CHECKSUM_CRC32 | CHECKSUM_SHA1, raw: DIGEST.to_vec(), encoded: "AQIDBA==".into(), want_parts: 0 };
    let part = new_checksum_from_data(CHECKSUM_CRC32, DIGITS).unwrap();
    let error = combined.add_part(part, 9).unwrap_err();
    assert!(error.to_string().contains("unknown checksum type"), "{error}");
}

#[test]
fn flags_show_in_the_full_name_only_when_set() {
    assert_eq!(CHECKSUM_NONE.string(), "");
    assert_eq!(CHECKSUM_NONE.raw_byte_len(), 0);
    assert_eq!(CHECKSUM_CRC32.string_full(), "CRC32");
    assert_eq!(CHECKSUM_NONE.string_full(), "");
    assert_eq!((CHECKSUM_SHA256 | CHECKSUM_TRAILING).string_full(), "SHA256|TRAILING");
    assert_eq!((CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_FULL_OBJECT).obj_type(), "FULL_OBJECT");
    assert_eq!(CHECKSUM_CRC32.obj_type(), "FULL_OBJECT");
}

#[test]
fn the_object_type_header_selects_the_algorithm_family() {
    assert_eq!(new_checksum_type("SHA1", "FULL_OBJECT"), CHECKSUM_INVALID);
    assert_eq!(new_checksum_type("SHA1", "COMPOSITE"), CHECKSUM_SHA1);
    assert_eq!(new_checksum_type("sha256", ""), CHECKSUM_SHA256);
    assert_eq!(new_checksum_type("CRC64NVME", "FULL_OBJECT"), CHECKSUM_CRC64_NVME);
    assert_eq!(new_checksum_type("CRC64NVME", ""), CHECKSUM_CRC64_NVME);
}

#[test]
fn varints_of_ten_bytes_are_bounded() {
    let max = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
    assert_eq!(binary_uvarint(&max), (u64::MAX, 10));
    let too_big = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x02];
    assert_eq!(binary_uvarint(&too_big), (0, -10), "bit 64 is set");
}

fn parse(pairs: &[(&str, &str)]) -> Result<Option<Checksum>, String> {
    get_content_checksum(&headers(pairs)).map_err(|error| error.to_string())
}

#[test]
fn an_algorithm_header_without_a_value_means_no_checksum() {
    assert_eq!(parse(&[("x-amz-checksum-algorithm", "CRC32")]), Ok(None));
}

#[test]
fn two_checksum_headers_are_one_too_many() {
    let error = parse(&[("x-amz-checksum-crc32", DIGITS_CRC32_B64), ("x-amz-checksum-crc32c", DIGITS_CRC32C_B64)]).unwrap_err();
    assert!(error.contains("invalid checksum"), "{error}");
}

#[test]
fn the_full_object_type_needs_a_mergeable_checksum_header() {
    let ok = parse(&[("x-amz-checksum-crc32", DIGITS_CRC32_B64), ("x-amz-checksum-type", "FULL_OBJECT")]).unwrap().unwrap();
    assert!(ok.type_.full_object_requested() && ok.type_.is(CHECKSUM_CRC32));
    let zero_sha256 = format!("{}=", "A".repeat(43));
    assert!(parse(&[("x-amz-checksum-sha256", &zero_sha256), ("x-amz-checksum-type", "FULL_OBJECT")]).is_err());
    assert!(parse(&[("x-amz-checksum-sha256", &zero_sha256)]).unwrap().is_some(), "the digest itself is fine without the type");
    assert!(parse(&[("x-amz-checksum-crc64nvme", DIGITS_CRC64NVME_B64), ("x-amz-checksum-type", "COMPOSITE")]).is_err());
}

#[test]
fn a_trailer_announcement_honours_the_object_type() {
    let full = parse(&[("x-amz-trailer", "x-amz-checksum-crc32"), ("x-amz-checksum-type", "FULL_OBJECT")]).unwrap().unwrap();
    assert!(full.type_.trailing() && full.type_.full_object_requested());
    assert!(parse(&[("x-amz-trailer", "x-amz-checksum-sha256"), ("x-amz-checksum-type", "FULL_OBJECT")]).is_err(), "a SHA cannot be merged");
    assert!(parse(&[("x-amz-trailer", "x-amz-checksum-crc64nvme"), ("x-amz-checksum-type", "COMPOSITE")]).is_err(), "CRC64NVME is always full object");
    assert!(parse(&[("x-amz-trailer", "x-amz-checksum-crc32"), ("x-amz-checksum-type", "COMPOSITE")]).unwrap().is_some());
    let other = parse(&[("x-amz-trailer", "x-custom, x-amz-checksum-crc32")]).unwrap().unwrap();
    assert!(other.type_.trailing(), "other trailers are none of our business");
}
