//! `ChecksumType`: the meaning of every flag, the header it names, its digest size and its hasher.
use crate::internal::hash::checksum::ChecksumType;
use crate::internal::hash::checksum::constants::*;
use crate::internal::headers as xhttp;

fn digest_of(checksum_type: ChecksumType, data: &[u8]) -> Vec<u8> {
    let mut hasher = checksum_type.hasher().expect("a known algorithm has a hasher");
    hasher.update(data);
    hasher.box_clone().finalize().to_vec()
}

#[test]
fn is_reports_whether_every_bit_of_a_type_is_present() {
    assert!(CHECKSUM_NONE.is(CHECKSUM_NONE), "none is none");
    assert!(!CHECKSUM_NONE.is(CHECKSUM_CRC32), "none carries no algorithm bit");
    let multipart_crc32 = CHECKSUM_CRC32 | CHECKSUM_MULTIPART;
    assert!(multipart_crc32.is(CHECKSUM_CRC32), "the algorithm survives the flag");
    assert!(multipart_crc32.is(CHECKSUM_MULTIPART));
    assert!(!multipart_crc32.is(CHECKSUM_CRC64_NVME), "a bit that is absent is not there");
    assert_eq!(multipart_crc32.base(), CHECKSUM_CRC32, "the flags do not change the algorithm");
    assert_eq!((CHECKSUM_MULTIPART | CHECKSUM_TRAILING).base(), CHECKSUM_NONE, "a flag alone has no algorithm");
}

#[test]
fn the_operators_combine_and_clear_bits() {
    assert_eq!(CHECKSUM_CRC32 | CHECKSUM_SHA1, ChecksumType((1 << 3) | (1 << 2)));
    assert_eq!(CHECKSUM_CRC32 & CHECKSUM_SHA1, CHECKSUM_NONE);
    assert_eq!((CHECKSUM_CRC32 | CHECKSUM_MULTIPART) & CHECKSUM_MULTIPART, CHECKSUM_MULTIPART);
    let mut kind = CHECKSUM_CRC32;
    kind |= CHECKSUM_TRAILING;
    assert_eq!(kind, CHECKSUM_CRC32 | CHECKSUM_TRAILING);
    kind ^= CHECKSUM_TRAILING;
    assert_eq!(kind, CHECKSUM_CRC32, "xor clears the bit it sets");
    assert_eq!(ChecksumType::default(), CHECKSUM_NONE);
}

#[test]
fn key_names_the_header_of_each_algorithm() {
    assert_eq!(CHECKSUM_CRC32.key(), xhttp::AMZ_CHECKSUM_CRC32);
    assert_eq!(CHECKSUM_CRC32_C.key(), xhttp::AMZ_CHECKSUM_CRC32_C);
    assert_eq!(CHECKSUM_SHA1.key(), xhttp::AMZ_CHECKSUM_SHA1);
    assert_eq!(CHECKSUM_SHA256.key(), xhttp::AMZ_CHECKSUM_SHA256);
    assert_eq!(CHECKSUM_CRC64_NVME.key(), xhttp::AMZ_CHECKSUM_CRC64_NVME);
    assert_eq!(CHECKSUM_NONE.key(), "", "none has no header");
    assert_eq!(CHECKSUM_INVALID.key(), "", "an unknown algorithm has no header");
    assert_eq!((CHECKSUM_MULTIPART | CHECKSUM_TRAILING).key(), "", "a flag is not an algorithm");
}

#[test]
fn raw_byte_len_is_the_digest_size_of_the_algorithm() {
    assert_eq!(CHECKSUM_CRC32.raw_byte_len(), 4);
    assert_eq!(CHECKSUM_CRC32_C.raw_byte_len(), 4);
    assert_eq!(CHECKSUM_SHA1.raw_byte_len(), 20);
    assert_eq!(CHECKSUM_SHA256.raw_byte_len(), 32);
    assert_eq!(CHECKSUM_CRC64_NVME.raw_byte_len(), 8);
    assert_eq!(CHECKSUM_NONE.raw_byte_len(), 0);
    assert_eq!(CHECKSUM_INVALID.raw_byte_len(), 0);
}

#[test]
fn is_set_refuses_invalid_types_and_types_without_an_algorithm() {
    assert!(CHECKSUM_CRC32.is_set());
    assert!((CHECKSUM_CRC32 | CHECKSUM_MULTIPART).is_set());
    assert!(!CHECKSUM_NONE.is_set(), "no checksum is not set");
    assert!(!CHECKSUM_INVALID.is_set());
    assert!(!(CHECKSUM_INVALID | CHECKSUM_CRC32).is_set(), "invalid wins over a known algorithm");
    assert!(!CHECKSUM_MULTIPART.is_set(), "a flag without an algorithm is not a checksum");
}

#[test]
fn string_names_the_algorithm_and_calls_the_unknown_invalid() {
    assert_eq!(CHECKSUM_CRC32.string(), "CRC32");
    assert_eq!(CHECKSUM_CRC32_C.string(), "CRC32C");
    assert_eq!(CHECKSUM_SHA1.string(), "SHA1");
    assert_eq!(CHECKSUM_SHA256.string(), "SHA256");
    assert_eq!(CHECKSUM_CRC64_NVME.string(), "CRC64NVME");
    assert_eq!(CHECKSUM_NONE.string(), "");
    assert_eq!(CHECKSUM_INVALID.string(), "invalid");
    assert_eq!((CHECKSUM_MULTIPART | CHECKSUM_TRAILING).string(), "invalid");
}

#[test]
fn string_full_adds_the_flags_in_their_fixed_order() {
    let everything = CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART | CHECKSUM_TRAILING | CHECKSUM_FULL_OBJECT;
    assert_eq!(everything.string_full(), "CRC32|MULTIPART|INCLUDESMP|TRAILING|FULLOBJ");
    assert_eq!(CHECKSUM_CRC32.string_full(), "CRC32");
    assert_eq!(CHECKSUM_MULTIPART.string_full(), "invalid|MULTIPART", "an algorithm-less type still reports its flags");
}

#[test]
fn full_object_requested_is_the_flag_or_the_only_mergeable_64_bit_crc() {
    assert!(CHECKSUM_CRC64_NVME.full_object_requested(), "a CRC64-NVME composite is not defined, so it is always the full object");
    assert!((CHECKSUM_CRC32 | CHECKSUM_FULL_OBJECT).full_object_requested());
    assert!(!CHECKSUM_CRC32.full_object_requested());
    assert!(!CHECKSUM_SHA256.full_object_requested());
}

#[test]
fn obj_type_answers_composite_only_for_a_multipart_that_is_not_the_full_object() {
    assert!(CHECKSUM_MULTIPART.is_multipart_composite());
    assert!((CHECKSUM_MULTIPART | CHECKSUM_CRC32).is_multipart_composite());
    assert!(!(CHECKSUM_MULTIPART | CHECKSUM_FULL_OBJECT).is_multipart_composite());
    assert!(!(CHECKSUM_MULTIPART | CHECKSUM_CRC64_NVME).is_multipart_composite());
    assert!(!CHECKSUM_CRC32.is_multipart_composite(), "a singlepart object is not a composite");
    assert_eq!((CHECKSUM_MULTIPART | CHECKSUM_CRC32).obj_type(), xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE);
    assert_eq!(CHECKSUM_CRC32.obj_type(), xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT);
    assert_eq!((CHECKSUM_MULTIPART | CHECKSUM_CRC64_NVME).obj_type(), xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT);
}

#[test]
fn can_merge_is_true_only_for_the_crc_flavours() {
    assert!(CHECKSUM_CRC32.can_merge());
    assert!(CHECKSUM_CRC32_C.can_merge());
    assert!(CHECKSUM_CRC64_NVME.can_merge());
    assert!(!CHECKSUM_SHA1.can_merge());
    assert!(!CHECKSUM_SHA256.can_merge());
    assert!(!CHECKSUM_NONE.can_merge());
}

#[test]
fn every_algorithm_hashes_the_check_input_to_its_published_digest() {
    // The published check value of a CRC is the digest of "123456789"; the two hashes are the well known digests of "hello".
    assert_eq!(hex::encode(digest_of(CHECKSUM_CRC32, b"123456789")), "cbf43926");
    assert_eq!(hex::encode(digest_of(CHECKSUM_CRC32_C, b"123456789")), "e3069283");
    assert_eq!(hex::encode(digest_of(CHECKSUM_CRC64_NVME, b"123456789")), "ae8b14860a799888");
    assert_eq!(hex::encode(digest_of(CHECKSUM_SHA1, b"hello")), "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d");
    assert_eq!(hex::encode(digest_of(CHECKSUM_SHA256, b"hello")), "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824");
    assert_eq!(digest_of(CHECKSUM_SHA256, b"hello").len(), crate::internal::hash::sha256::SIZE);
}

#[test]
fn the_flags_of_a_type_keep_the_hasher_of_its_algorithm() {
    let flagged = CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART;
    assert_eq!(digest_of(flagged, b"123456789"), digest_of(CHECKSUM_CRC32, b"123456789"));
    assert_eq!(digest_of(CHECKSUM_SHA256 | CHECKSUM_TRAILING, b"hello"), digest_of(CHECKSUM_SHA256, b"hello"));
}

#[test]
fn a_type_without_an_algorithm_has_no_hasher() {
    assert!(CHECKSUM_NONE.hasher().is_none());
    assert!(CHECKSUM_INVALID.hasher().is_none());
    assert!(CHECKSUM_MULTIPART.hasher().is_none());
    assert!(CHECKSUM_TRAILING.hasher().is_none());
}

#[test]
fn trailing_reports_the_trailing_flag_only() {
    assert!(CHECKSUM_TRAILING.trailing());
    assert!((CHECKSUM_SHA256 | CHECKSUM_TRAILING).trailing());
    assert!(!CHECKSUM_SHA256.trailing());
    assert!(!CHECKSUM_NONE.trailing());
}
