//! `ChecksumType`, `Checksum` and their binary / textual encodings, with known check values.
use crate::common::{ABC_SHA256, DIGITS, DIGITS_CRC32C_B64, DIGITS_CRC32_B64, DIGITS_CRC64NVME_B64};
use s3lite_hash::internal::hash::{
    BASE_CHECKSUM_TYPES, CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_CRC64_NVME,
    CHECKSUM_FULL_OBJECT, CHECKSUM_INCLUDES_MULTIPART, CHECKSUM_INVALID, CHECKSUM_MULTIPART,
    CHECKSUM_NONE, CHECKSUM_SHA1, CHECKSUM_SHA256, CHECKSUM_TRAILING, Checksum, ChecksumMismatch,
    ChecksumType, binary_put_uvarint, binary_uvarint, checksum, checksum_from_bytes,
    checksum_string_to_type, is_checksum_mismatch, new_checksum_from_data, new_checksum_string,
    new_checksum_type, read_check_sums, read_part_check_sums,
};
use base64::Engine as _;

fn digest_of(checksum_type: ChecksumType, data: &[u8]) -> Vec<u8> {
    let mut hasher = checksum_type.hasher().expect("hasher");
    hasher.update(data);
    hasher.box_clone().finalize().to_vec()
}

#[test]
fn hashers_produce_the_published_check_values() {
    use base64::Engine as _;
    let b64 = |item| base64::engine::general_purpose::STANDARD.encode(digest_of(item, DIGITS));
    assert_eq!(b64(CHECKSUM_CRC32), DIGITS_CRC32_B64);
    assert_eq!(b64(CHECKSUM_CRC32_C), DIGITS_CRC32C_B64);
    assert_eq!(b64(CHECKSUM_CRC64_NVME), DIGITS_CRC64NVME_B64);
    assert_eq!(hex::encode(digest_of(CHECKSUM_SHA256, b"abc")), ABC_SHA256);
    assert_eq!(hex::encode(digest_of(CHECKSUM_SHA1, b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
}

#[test]
fn hashers_are_incremental_and_clone_independently() {
    for base_checksum_type in BASE_CHECKSUM_TYPES {
        let whole = digest_of(base_checksum_type, DIGITS);
        let mut hasher = base_checksum_type.hasher().unwrap();
        hasher.update(&DIGITS[..4]);
        let mut fork = hasher.box_clone();
        hasher.update(&DIGITS[4..]);
        assert_eq!(hasher.finalize().to_vec(), whole, "{}", base_checksum_type.string());
        assert_eq!(fork.output_size(), base_checksum_type.raw_byte_len());
        fork.update(&DIGITS[4..]);
        assert_eq!(fork.finalize().to_vec(), whole, "a clone continues on its own state");
    }
}

#[test]
fn crc_hashers_reject_a_wrong_sized_output_buffer_and_reset() {
    for item in [CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_CRC64_NVME] {
        let mut hasher = item.hasher().unwrap();
        hasher.update(DIGITS);
        let mut wrong = vec![0u8; item.raw_byte_len() + 1];
        assert!(hasher.box_clone().finalize_into_reset(&mut wrong).is_err());
        assert!(hasher.finalize_into_reset(&mut wrong).is_err());
        let mut buffer = vec![0u8; item.raw_byte_len()];
        hasher.finalize_into_reset(&mut buffer).unwrap();
        assert_eq!(buffer, digest_of(item, DIGITS));
        hasher.update(b"x");
        assert_eq!(hasher.box_clone().finalize().to_vec(), digest_of(item, b"x"), "the state was reset");
        hasher.reset();
        hasher.update(b"y");
        assert_eq!(hasher.finalize().to_vec(), digest_of(item, b"y"));
    }
}

#[test]
fn type_names_keys_and_sizes() {
    let table = [
        (CHECKSUM_CRC32, "CRC32", "x-amz-checksum-crc32", 4),
        (CHECKSUM_CRC32_C, "CRC32C", "x-amz-checksum-crc32c", 4),
        (CHECKSUM_SHA1, "SHA1", "x-amz-checksum-sha1", 20),
        (CHECKSUM_SHA256, "SHA256", "x-amz-checksum-sha256", 32),
        (CHECKSUM_CRC64_NVME, "CRC64NVME", "x-amz-checksum-crc64nvme", 8),
    ];
    for (token, name, key, len) in table {
        assert_eq!((token.string(), token.key(), token.raw_byte_len()), (name.to_string(), key.to_string(), len));
        assert_eq!(checksum_string_to_type(&name.to_lowercase()), token, "names are case insensitive");
        assert!(token.is_set() && token.hasher().is_some());
    }
    assert_eq!(checksum_string_to_type(""), CHECKSUM_NONE);
    assert_eq!(checksum_string_to_type("md5"), CHECKSUM_INVALID);
    assert!(!CHECKSUM_NONE.is_set() && !CHECKSUM_INVALID.is_set());
    assert!(CHECKSUM_NONE.hasher().is_none() && CHECKSUM_NONE.key().is_empty());
    assert_eq!(CHECKSUM_INVALID.string(), "invalid");
}

#[test]
fn object_type_follows_flags_and_algorithm() {
    assert_eq!(new_checksum_type("CRC32", "FULL_OBJECT"), CHECKSUM_CRC32 | CHECKSUM_FULL_OBJECT);
    assert_eq!(new_checksum_type("CRC32", "COMPOSITE"), CHECKSUM_CRC32);
    assert_eq!(new_checksum_type("CRC32", ""), CHECKSUM_CRC32);
    assert_eq!(new_checksum_type("SHA256", "FULL_OBJECT"), CHECKSUM_INVALID, "only the CRCs can be merged");
    assert_eq!(new_checksum_type("CRC64NVME", "COMPOSITE"), CHECKSUM_INVALID);
    assert_eq!(new_checksum_type("CRC32", "WHATEVER"), CHECKSUM_INVALID);
    assert_eq!(new_checksum_type("", ""), CHECKSUM_NONE);
    assert_eq!(new_checksum_type("", "FULL_OBJECT"), CHECKSUM_INVALID);
    assert_eq!(CHECKSUM_CRC64_NVME.obj_type(), "FULL_OBJECT");
    assert_eq!((CHECKSUM_SHA1 | CHECKSUM_MULTIPART).obj_type(), "COMPOSITE");
    assert!((CHECKSUM_SHA1 | CHECKSUM_MULTIPART).is_multipart_composite());
    assert!(!(CHECKSUM_CRC32_C | CHECKSUM_MULTIPART | CHECKSUM_FULL_OBJECT).is_multipart_composite());
    assert!(CHECKSUM_CRC32.can_merge() && !CHECKSUM_SHA256.can_merge());
    assert_eq!(CHECKSUM_NONE.obj_type(), "FULL_OBJECT", "no checksum at all is not multipart");
}

#[test]
fn string_full_lists_every_flag() {
    let token = CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART | CHECKSUM_TRAILING | CHECKSUM_FULL_OBJECT;
    assert_eq!(token.string_full(), "CRC32|MULTIPART|INCLUDESMP|TRAILING|FULLOBJ");
    assert!(token.trailing() && token.full_object_requested());
    assert_eq!(token.base(), CHECKSUM_CRC32);
    let mut x = CHECKSUM_CRC32;
    x |= CHECKSUM_TRAILING;
    x ^= CHECKSUM_TRAILING;
    assert_eq!(x, CHECKSUM_CRC32);
}

#[test]
fn checksum_from_data_matches_the_hasher() {
    let checksum_from_data = new_checksum_from_data(CHECKSUM_CRC32_C, DIGITS).unwrap();
    assert_eq!(checksum_from_data.encoded, DIGITS_CRC32C_B64);
    assert!(checksum_from_data.valid() && checksum_from_data.matches(DIGITS, 0).is_ok());
    assert!(new_checksum_from_data(CHECKSUM_NONE, DIGITS).is_none());
    let error = checksum_from_data.matches(b"other", 0).unwrap_err();
    assert!(is_checksum_mismatch(&error));
    let found = s3lite_errkit::find::<_, ChecksumMismatch>(&error).unwrap();
    assert_eq!((found.algorithm.as_str(), found.want.as_str()), ("CRC32C", DIGITS_CRC32C_B64));
}

#[test]
fn checksum_strings_validate_length_and_multipart_suffix() {
    let checksum_string = new_checksum_string("CRC32", DIGITS_CRC32_B64).unwrap();
    assert_eq!((checksum_string.raw.len(), checksum_string.want_parts), (4, 0));
    assert!(new_checksum_string("CRC32", "AAAA").is_none(), "3 bytes is not a CRC32");
    assert!(new_checksum_string("CRC32", "!!!!").is_none());
    assert!(new_checksum_string("BOGUS", DIGITS_CRC32_B64).is_none());
    let mp = new_checksum_string("CRC32", &format!("{DIGITS_CRC32_B64}-3")).unwrap();
    assert!(mp.type_.is(CHECKSUM_MULTIPART));
    assert_eq!(mp.want_parts, 3);
    assert!(mp.matches(DIGITS, 3).is_ok());
    assert!(is_checksum_mismatch(&mp.matches(DIGITS, 2).unwrap_err()), "part count differs");
    for bad in ["x-1", "AAAA=-1-2", "y/Q5Jg==-x"] {
        assert!(new_checksum_string("CRC32", bad).is_none(), "{bad}");
    }
}

#[test]
fn binary_encoding_round_trips() {
    let mut checksum_from_data = new_checksum_from_data(CHECKSUM_SHA256, b"abc").unwrap();
    let bytes = checksum_from_data.append_to(vec![], None);
    let back = checksum_from_bytes(&bytes).unwrap();
    assert_eq!(back, checksum_from_data);
    assert_eq!(back.as_map().unwrap().len(), 2);
    assert!(checksum_from_bytes(&[]).is_none());
    assert!(checksum_from_bytes(&bytes[..bytes.len() - 1]).is_none(), "truncated digest");
    assert!(checksum_from_bytes(&[0xff; 12]).is_none(), "varint overflow");
}

fn multipart_checksum(flags: ChecksumType, parts: i64) -> Checksum {
    Checksum { type_: CHECKSUM_CRC32 | CHECKSUM_MULTIPART | flags, raw: vec![1, 2, 3, 4], encoded: "AQIDBA==".into(), want_parts: parts }
}

#[test]
fn multipart_encoding_carries_the_part_count() {
    let checksum = multipart_checksum(CHECKSUM_NONE, 2).append_to(vec![], None);
    let back = checksum_from_bytes(&checksum).unwrap();
    assert_eq!((back.raw.clone(), back.want_parts), (vec![1, 2, 3, 4], 2));
    let (map, is_mp) = read_check_sums(&checksum, 0);
    assert!(is_mp);
    assert_eq!(map.unwrap()["CRC32"], "AQIDBA==-2");
}

#[test]
fn multipart_encoding_can_carry_every_part_digest() {
    let parts = [[1u8, 1, 1, 1], [2, 2, 2, 2], [3, 3, 3, 3]].concat();
    let checksum = multipart_checksum(CHECKSUM_INCLUDES_MULTIPART, 0).append_to(vec![], Some(&parts));
    assert_eq!(checksum_from_bytes(&checksum).unwrap().want_parts, 3, "counted from the part digests");
    assert_eq!(read_check_sums(&checksum, 2).0.unwrap()["CRC32"], "AgICAg==", "part 2");
    assert_eq!(read_check_sums(&checksum, 9).0, None, "a part past the end has no checksum");
    let all = read_part_check_sums(&checksum);
    assert_eq!(all.len(), 3);
    assert_eq!(all[2].as_ref().unwrap()["CRC32"], "AwMDAw==");
}

#[test]
fn part_digests_of_the_wrong_size_are_dropped() {
    let mut checksum = multipart_checksum(CHECKSUM_INCLUDES_MULTIPART, 1);
    let append_to = checksum.append_to(vec![], Some(&[1, 2, 3]));
    assert_eq!(checksum_from_bytes(&append_to).unwrap().want_parts, 0, "3 bytes cannot be whole 4 byte digests");
}

#[test]
fn append_to_skips_a_digest_of_the_wrong_size() {
    let mut checksum = Checksum { type_: CHECKSUM_SHA256, raw: vec![1, 2, 3], encoded: "AQID".into(), want_parts: 0 };
    assert_eq!(checksum.append_to(vec![42], None), vec![42]);
    assert!(!checksum.valid());
}

#[test]
fn corrupt_stored_counts_do_not_overflow_or_allocate() {
    // type = CRC32 | MULTIPART | INCLUDESMP, digest, then a part count of 2^62 (a 9 byte varint).
    let mut items = vec![0u8; 0];
    let mut temporary = [0u8; 5];
    let n = binary_put_uvarint(&mut temporary, (CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART).0 as u64);
    items.extend_from_slice(&temporary[..n]);
    items.extend_from_slice(&[1, 2, 3, 4]);
    items.extend_from_slice(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x40]);
    assert!(read_part_check_sums(&items).is_empty(), "no digest follows the count");
    let (map, is_mp) = read_check_sums(&items, 1);
    assert!(is_mp && map.is_none());
    assert!(checksum_from_bytes(&items).is_none());
}

#[test]
fn varints_round_trip_and_reject_overflow() {
    let mut buffer = [0u8; 10];
    for item in [0u64, 1, 127, 128, 300, u32::MAX as u64, 1 << 62] {
        let n = binary_put_uvarint(&mut buffer, item);
        assert_eq!(binary_uvarint(&buffer[..n]), (item, n as i64), "{item}");
    }
    assert_eq!(binary_uvarint(&[]), (0, 0));
    assert_eq!(binary_uvarint(&[0x80]), (0, 0), "unterminated");
    assert!(binary_uvarint(&[0xff; 11]).1 < 0, "more than ten bytes overflows");
}
