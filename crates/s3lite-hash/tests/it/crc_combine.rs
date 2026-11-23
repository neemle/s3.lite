//! `Checksum::AddPart`, `crc32Combine`, `crc64Combine`: merging part CRCs as if the contents were appended.
use crate::common::DIGITS;
use s3lite_hash::internal::hash::{
    CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_CRC64_NVME, CHECKSUM_SHA256, CRC32_CASTAGNOLI,
    CRC32_IEEE, CRC64_NVME_POLYNOMIAL, Checksum, ChecksumType, crc32_combine, crc64_combine,
    new_checksum_from_data,
};
use base64::Engine as _;

fn of(checksum_type: ChecksumType, data: &[u8]) -> Checksum {
    new_checksum_from_data(checksum_type, data).expect("checksum")
}

#[test]
fn merged_part_checksums_equal_the_checksum_of_the_whole() {
    for checksum_type in [CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_CRC64_NVME] {
        for split in 0..=DIGITS.len() {
            let (left_part, right_part) = DIGITS.split_at(split);
            let mut acc = of(checksum_type, left_part);
            acc.add_part(of(checksum_type, right_part), right_part.len() as i64).unwrap();
            let whole = of(checksum_type, DIGITS);
            assert_eq!(acc.raw, whole.raw, "{} split at {split}", checksum_type.string());
            assert_eq!(acc.encoded, whole.encoded);
        }
    }
}

#[test]
fn many_parts_merge_in_order() {
    let data: Vec<u8> = (0..=255u8).cycle().take(5000).collect();
    let mut acc = Checksum { type_: CHECKSUM_CRC32_C, ..Default::default() };
    for chunk in data.chunks(777) {
        acc.add_part(of(CHECKSUM_CRC32_C, chunk), chunk.len() as i64).unwrap();
    }
    assert_eq!(acc.encoded, of(CHECKSUM_CRC32_C, &data).encoded);
}

#[test]
fn an_empty_first_part_seeds_the_accumulator() {
    let mut acc = Checksum { type_: CHECKSUM_CRC32, ..Default::default() };
    let empty = of(CHECKSUM_CRC32, b"");
    acc.add_part(empty.clone(), 0).unwrap();
    assert_eq!(acc.raw, empty.raw, "a zero length object still has the checksum of zero bytes");
    acc.add_part(of(CHECKSUM_CRC32, b"x"), 0).unwrap();
    assert_eq!(acc.raw, empty.raw, "zero bytes appended change nothing");
}

#[test]
fn unmergeable_and_mismatched_types_are_rejected() {
    let mut acc = of(CHECKSUM_CRC32, b"a");
    assert!(acc.add_part(of(CHECKSUM_SHA256, b"b"), 1).is_err(), "sha256 cannot merge");
    assert!(acc.add_part(of(CHECKSUM_CRC32_C, b"b"), 1).is_err(), "types differ");
    let broken = Checksum { type_: CHECKSUM_CRC32, raw: vec![1, 2], encoded: "AQI=".into(), want_parts: 0 };
    assert!(acc.add_part(broken.clone(), 1).is_err(), "invalid part checksum");
    let mut bad_base = broken;
    assert!(bad_base.add_part(of(CHECKSUM_CRC32, b"b"), 1).is_err(), "invalid base checksum");
}

#[test]
fn combine_ignores_non_positive_lengths() {
    assert_eq!(crc32_combine(CRC32_IEEE, 7, 9, 0), 7);
    assert_eq!(crc32_combine(CRC32_IEEE, 7, 9, -4), 7);
    assert_eq!(crc64_combine(CRC64_NVME_POLYNOMIAL.reverse_bits(), 7, 9, 0), 7);
    assert_eq!(crc64_combine(CRC64_NVME_POLYNOMIAL.reverse_bits(), 7, 9, -1), 7);
}

#[test]
fn combine_handles_large_lengths_without_overflow() {
    let big = i64::MAX;
    let c32 = crc32_combine(CRC32_CASTAGNOLI, 0x1234_5678, 0x9abc_def0, big);
    assert_eq!(c32, crc32_combine(CRC32_CASTAGNOLI, 0x1234_5678, 0x9abc_def0, big), "deterministic");
    let c64 = crc64_combine(CRC64_NVME_POLYNOMIAL.reverse_bits(), 1, 2, big);
    assert_eq!(c64, crc64_combine(CRC64_NVME_POLYNOMIAL.reverse_bits(), 1, 2, big));
}
