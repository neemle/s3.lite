//! `Checksum::AddPart`, `crc32Combine`, `crc64Combine`: merging part CRCs as if the contents were appended.
use super::common::*;
use s3lite_hash::internal::hash::*;

fn of(t: ChecksumType, data: &[u8]) -> Checksum {
    NewChecksumFromData(t, data).expect("checksum")
}

#[test]
fn merged_part_checksums_equal_the_checksum_of_the_whole() {
    for t in [ChecksumCRC32, ChecksumCRC32C, ChecksumCRC64NVME] {
        for split in 0..=DIGITS.len() {
            let (a, b) = DIGITS.split_at(split);
            let mut acc = of(t, a);
            acc.AddPart(of(t, b), b.len() as i64).unwrap();
            let whole = of(t, DIGITS);
            assert_eq!(acc.Raw, whole.Raw, "{} split at {split}", t.String());
            assert_eq!(acc.Encoded, whole.Encoded);
        }
    }
}

#[test]
fn many_parts_merge_in_order() {
    let data: Vec<u8> = (0..=255u8).cycle().take(5000).collect();
    let mut acc = Checksum { Type: ChecksumCRC32C, ..Default::default() };
    for chunk in data.chunks(777) {
        acc.AddPart(of(ChecksumCRC32C, chunk), chunk.len() as i64).unwrap();
    }
    assert_eq!(acc.Encoded, of(ChecksumCRC32C, &data).Encoded);
}

#[test]
fn an_empty_first_part_seeds_the_accumulator() {
    let mut acc = Checksum { Type: ChecksumCRC32, ..Default::default() };
    let empty = of(ChecksumCRC32, b"");
    acc.AddPart(empty.clone(), 0).unwrap();
    assert_eq!(acc.Raw, empty.Raw, "a zero length object still has the checksum of zero bytes");
    acc.AddPart(of(ChecksumCRC32, b"x"), 0).unwrap();
    assert_eq!(acc.Raw, empty.Raw, "zero bytes appended change nothing");
}

#[test]
fn unmergeable_and_mismatched_types_are_rejected() {
    let mut acc = of(ChecksumCRC32, b"a");
    assert!(acc.AddPart(of(ChecksumSHA256, b"b"), 1).is_err(), "sha256 cannot merge");
    assert!(acc.AddPart(of(ChecksumCRC32C, b"b"), 1).is_err(), "types differ");
    let broken = Checksum { Type: ChecksumCRC32, Raw: vec![1, 2], Encoded: "AQI=".into(), WantParts: 0 };
    assert!(acc.AddPart(broken.clone(), 1).is_err(), "invalid part checksum");
    let mut bad_base = broken;
    assert!(bad_base.AddPart(of(ChecksumCRC32, b"b"), 1).is_err(), "invalid base checksum");
}

#[test]
fn combine_ignores_non_positive_lengths() {
    assert_eq!(crc32Combine(crc32_IEEE, 7, 9, 0), 7);
    assert_eq!(crc32Combine(crc32_IEEE, 7, 9, -4), 7);
    assert_eq!(crc64Combine(crc64NVMEPolynomial.reverse_bits(), 7, 9, 0), 7);
    assert_eq!(crc64Combine(crc64NVMEPolynomial.reverse_bits(), 7, 9, -1), 7);
}

#[test]
fn combine_handles_large_lengths_without_overflow() {
    let big = i64::MAX;
    let c32 = crc32Combine(crc32_Castagnoli, 0x1234_5678, 0x9abc_def0, big);
    assert_eq!(c32, crc32Combine(crc32_Castagnoli, 0x1234_5678, 0x9abc_def0, big), "deterministic");
    let c64 = crc64Combine(crc64NVMEPolynomial.reverse_bits(), 1, 2, big);
    assert_eq!(c64, crc64Combine(crc64NVMEPolynomial.reverse_bits(), 1, 2, big));
}
