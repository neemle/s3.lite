//! `ChecksumType`, `Checksum` and their binary / textual encodings, with known check values.
use super::common::*;
use s3lite_hash::internal::hash::*;

fn digest_of(t: ChecksumType, data: &[u8]) -> Vec<u8> {
    let mut h = t.Hasher().expect("hasher");
    h.update(data);
    h.box_clone().finalize().to_vec()
}

#[test]
fn hashers_produce_the_published_check_values() {
    use base64::Engine as _;
    let b64 = |t| base64::engine::general_purpose::STANDARD.encode(digest_of(t, DIGITS));
    assert_eq!(b64(ChecksumCRC32), DIGITS_CRC32_B64);
    assert_eq!(b64(ChecksumCRC32C), DIGITS_CRC32C_B64);
    assert_eq!(b64(ChecksumCRC64NVME), DIGITS_CRC64NVME_B64);
    assert_eq!(hex::encode(digest_of(ChecksumSHA256, b"abc")), ABC_SHA256);
    assert_eq!(hex::encode(digest_of(ChecksumSHA1, b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
}

#[test]
fn hashers_are_incremental_and_clone_independently() {
    for t in BaseChecksumTypes {
        let whole = digest_of(t, DIGITS);
        let mut h = t.Hasher().unwrap();
        h.update(&DIGITS[..4]);
        let mut fork = h.box_clone();
        h.update(&DIGITS[4..]);
        assert_eq!(h.finalize().to_vec(), whole, "{}", t.String());
        assert_eq!(fork.output_size(), t.RawByteLen());
        fork.update(&DIGITS[4..]);
        assert_eq!(fork.finalize().to_vec(), whole, "a clone continues on its own state");
    }
}

#[test]
fn crc_hashers_reject_a_wrong_sized_output_buffer_and_reset() {
    for t in [ChecksumCRC32, ChecksumCRC32C, ChecksumCRC64NVME] {
        let mut h = t.Hasher().unwrap();
        h.update(DIGITS);
        let mut wrong = vec![0u8; t.RawByteLen() + 1];
        assert!(h.box_clone().finalize_into_reset(&mut wrong).is_err());
        assert!(h.finalize_into_reset(&mut wrong).is_err());
        let mut buf = vec![0u8; t.RawByteLen()];
        h.finalize_into_reset(&mut buf).unwrap();
        assert_eq!(buf, digest_of(t, DIGITS));
        h.update(b"x");
        assert_eq!(h.box_clone().finalize().to_vec(), digest_of(t, b"x"), "the state was reset");
        h.reset();
        h.update(b"y");
        assert_eq!(h.finalize().to_vec(), digest_of(t, b"y"));
    }
}

#[test]
fn type_names_keys_and_sizes() {
    let table = [
        (ChecksumCRC32, "CRC32", "x-amz-checksum-crc32", 4),
        (ChecksumCRC32C, "CRC32C", "x-amz-checksum-crc32c", 4),
        (ChecksumSHA1, "SHA1", "x-amz-checksum-sha1", 20),
        (ChecksumSHA256, "SHA256", "x-amz-checksum-sha256", 32),
        (ChecksumCRC64NVME, "CRC64NVME", "x-amz-checksum-crc64nvme", 8),
    ];
    for (t, name, key, len) in table {
        assert_eq!((t.String(), t.Key(), t.RawByteLen()), (name.to_string(), key.to_string(), len));
        assert_eq!(ChecksumStringToType(&name.to_lowercase()), t, "names are case insensitive");
        assert!(t.IsSet() && t.Hasher().is_some());
    }
    assert_eq!(ChecksumStringToType(""), ChecksumNone);
    assert_eq!(ChecksumStringToType("md5"), ChecksumInvalid);
    assert!(!ChecksumNone.IsSet() && !ChecksumInvalid.IsSet());
    assert!(ChecksumNone.Hasher().is_none() && ChecksumNone.Key().is_empty());
    assert_eq!(ChecksumInvalid.String(), "invalid");
}

#[test]
fn object_type_follows_flags_and_algorithm() {
    assert_eq!(NewChecksumType("CRC32", "FULL_OBJECT"), ChecksumCRC32 | ChecksumFullObject);
    assert_eq!(NewChecksumType("CRC32", "COMPOSITE"), ChecksumCRC32);
    assert_eq!(NewChecksumType("CRC32", ""), ChecksumCRC32);
    assert_eq!(NewChecksumType("SHA256", "FULL_OBJECT"), ChecksumInvalid, "only the CRCs can be merged");
    assert_eq!(NewChecksumType("CRC64NVME", "COMPOSITE"), ChecksumInvalid);
    assert_eq!(NewChecksumType("CRC32", "WHATEVER"), ChecksumInvalid);
    assert_eq!(NewChecksumType("", ""), ChecksumNone);
    assert_eq!(NewChecksumType("", "FULL_OBJECT"), ChecksumInvalid);
    assert_eq!(ChecksumCRC64NVME.ObjType(), "FULL_OBJECT");
    assert_eq!((ChecksumSHA1 | ChecksumMultipart).ObjType(), "COMPOSITE");
    assert!((ChecksumSHA1 | ChecksumMultipart).IsMultipartComposite());
    assert!(!(ChecksumCRC32C | ChecksumMultipart | ChecksumFullObject).IsMultipartComposite());
    assert!(ChecksumCRC32.CanMerge() && !ChecksumSHA256.CanMerge());
    assert_eq!(ChecksumNone.ObjType(), "FULL_OBJECT", "no checksum at all is not multipart");
}

#[test]
fn string_full_lists_every_flag() {
    let t = ChecksumCRC32 | ChecksumMultipart | ChecksumIncludesMultipart | ChecksumTrailing | ChecksumFullObject;
    assert_eq!(t.StringFull(), "CRC32|MULTIPART|INCLUDESMP|TRAILING|FULLOBJ");
    assert!(t.Trailing() && t.FullObjectRequested());
    assert_eq!(t.Base(), ChecksumCRC32);
    let mut x = ChecksumCRC32;
    x |= ChecksumTrailing;
    x ^= ChecksumTrailing;
    assert_eq!(x, ChecksumCRC32);
}

#[test]
fn checksum_from_data_matches_the_hasher() {
    let c = NewChecksumFromData(ChecksumCRC32C, DIGITS).unwrap();
    assert_eq!(c.Encoded, DIGITS_CRC32C_B64);
    assert!(c.Valid() && c.Matches(DIGITS, 0).is_ok());
    assert!(NewChecksumFromData(ChecksumNone, DIGITS).is_none());
    let err = c.Matches(b"other", 0).unwrap_err();
    assert!(IsChecksumMismatch(&err));
    let m = s3lite_errkit::find::<_, ChecksumMismatch>(&err).unwrap();
    assert_eq!((m.Algorithm.as_str(), m.Want.as_str()), ("CRC32C", DIGITS_CRC32C_B64));
}

#[test]
fn checksum_strings_validate_length_and_multipart_suffix() {
    let c = NewChecksumString("CRC32", DIGITS_CRC32_B64).unwrap();
    assert_eq!((c.Raw.len(), c.WantParts), (4, 0));
    assert!(NewChecksumString("CRC32", "AAAA").is_none(), "3 bytes is not a CRC32");
    assert!(NewChecksumString("CRC32", "!!!!").is_none());
    assert!(NewChecksumString("BOGUS", DIGITS_CRC32_B64).is_none());
    let mp = NewChecksumString("CRC32", &format!("{DIGITS_CRC32_B64}-3")).unwrap();
    assert!(mp.Type.Is(ChecksumMultipart));
    assert_eq!(mp.WantParts, 3);
    assert!(mp.Matches(DIGITS, 3).is_ok());
    assert!(IsChecksumMismatch(&mp.Matches(DIGITS, 2).unwrap_err()), "part count differs");
    for bad in ["x-1", "AAAA=-1-2", "y/Q5Jg==-x"] {
        assert!(NewChecksumString("CRC32", bad).is_none(), "{bad}");
    }
}

#[test]
fn binary_encoding_round_trips() {
    let mut c = NewChecksumFromData(ChecksumSHA256, b"abc").unwrap();
    let bytes = c.AppendTo(vec![], None);
    let back = ChecksumFromBytes(&bytes).unwrap();
    assert!(back.Equal(&c), "{back:?} vs {c:?}");
    assert_eq!(back.AsMap().unwrap().len(), 2);
    assert!(ChecksumFromBytes(&[]).is_none());
    assert!(ChecksumFromBytes(&bytes[..bytes.len() - 1]).is_none(), "truncated digest");
    assert!(ChecksumFromBytes(&[0xff; 12]).is_none(), "varint overflow");
}

fn multipart_checksum(flags: ChecksumType, parts: i64) -> Checksum {
    Checksum { Type: ChecksumCRC32 | ChecksumMultipart | flags, Raw: vec![1, 2, 3, 4], Encoded: "AQIDBA==".into(), WantParts: parts }
}

#[test]
fn multipart_encoding_carries_the_part_count() {
    let b = multipart_checksum(ChecksumNone, 2).AppendTo(vec![], None);
    let back = ChecksumFromBytes(&b).unwrap();
    assert_eq!((back.Raw.clone(), back.WantParts), (vec![1, 2, 3, 4], 2));
    let (map, is_mp) = ReadCheckSums(&b, 0);
    assert!(is_mp);
    assert_eq!(map.unwrap()["CRC32"], "AQIDBA==-2");
}

#[test]
fn multipart_encoding_can_carry_every_part_digest() {
    let parts = [[1u8, 1, 1, 1], [2, 2, 2, 2], [3, 3, 3, 3]].concat();
    let b = multipart_checksum(ChecksumIncludesMultipart, 0).AppendTo(vec![], Some(&parts));
    assert_eq!(ChecksumFromBytes(&b).unwrap().WantParts, 3, "counted from the part digests");
    assert_eq!(ReadCheckSums(&b, 2).0.unwrap()["CRC32"], "AgICAg==", "part 2");
    assert_eq!(ReadCheckSums(&b, 9).0, None, "a part past the end has no checksum");
    let all = ReadPartCheckSums(&b);
    assert_eq!(all.len(), 3);
    assert_eq!(all[2].as_ref().unwrap()["CRC32"], "AwMDAw==");
}

#[test]
fn part_digests_of_the_wrong_size_are_dropped() {
    let mut c = multipart_checksum(ChecksumIncludesMultipart, 1);
    let b = c.AppendTo(vec![], Some(&[1, 2, 3]));
    assert_eq!(ChecksumFromBytes(&b).unwrap().WantParts, 0, "3 bytes cannot be whole 4 byte digests");
}

#[test]
fn append_to_skips_a_digest_of_the_wrong_size() {
    let mut c = Checksum { Type: ChecksumSHA256, Raw: vec![1, 2, 3], Encoded: "AQID".into(), WantParts: 0 };
    assert_eq!(c.AppendTo(vec![42], None), vec![42]);
    assert!(!c.Valid());
}

#[test]
fn corrupt_stored_counts_do_not_overflow_or_allocate() {
    // type = CRC32 | MULTIPART | INCLUDESMP, digest, then a part count of 2^62 (a 9 byte varint).
    let mut b = vec![0u8; 0];
    let mut tmp = [0u8; 5];
    let n = binary_PutUvarint(&mut tmp, (ChecksumCRC32 | ChecksumMultipart | ChecksumIncludesMultipart).0 as u64);
    b.extend_from_slice(&tmp[..n]);
    b.extend_from_slice(&[1, 2, 3, 4]);
    b.extend_from_slice(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x40]);
    assert!(ReadPartCheckSums(&b).is_empty(), "no digest follows the count");
    let (map, is_mp) = ReadCheckSums(&b, 1);
    assert!(is_mp && map.is_none());
    assert!(ChecksumFromBytes(&b).is_none());
}

#[test]
fn varints_round_trip_and_reject_overflow() {
    let mut buf = [0u8; 10];
    for v in [0u64, 1, 127, 128, 300, u32::MAX as u64, 1 << 62] {
        let n = binary_PutUvarint(&mut buf, v);
        assert_eq!(binary_Uvarint(&buf[..n]), (v, n as i64), "{v}");
    }
    assert_eq!(binary_Uvarint(&[]), (0, 0));
    assert_eq!(binary_Uvarint(&[0x80]), (0, 0), "unterminated");
    assert!(binary_Uvarint(&[0xff; 11]).1 < 0, "more than ten bytes overflows");
}
