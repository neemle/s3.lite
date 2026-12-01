//! Merging part CRCs into a whole-object CRC: add_part, add_validated_crc_part and the GF(2) combine.
use super::{apply_zeros, crc_combine, gf2_matrix_square, gf2_matrix_times, zeros_operators};
use super::{CRC32_CASTAGNOLI, CRC32_IEEE, CRC64_NVME_POLYNOMIAL, crc32_combine, crc64_combine};
use crate::internal::hash::checksum::{
    CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_CRC64_NVME, CHECKSUM_FULL_OBJECT,
    CHECKSUM_INCLUDES_MULTIPART, CHECKSUM_MULTIPART, CHECKSUM_SHA256, Checksum, ChecksumType,
    new_checksum_from_data, new_checksum_string,
};

fn digest(checksum_type: ChecksumType, content: &[u8]) -> Checksum {
    new_checksum_from_data(checksum_type, content).expect("a known algorithm has a hasher")
}

const ALGORITHMS: [ChecksumType; 3] = [CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_CRC64_NVME];

#[test]
fn merged_part_crcs_equal_the_digest_of_the_concatenated_content() {
    for algorithm in ALGORITHMS {
        for first_len in [0usize, 1, 4, 8] {
            let (first, second) = b"12345678".split_at(first_len);
            let mut acc = digest(algorithm, first);
            acc.add_part(digest(algorithm, second), second.len() as i64)
                .expect("two parts of the same algorithm merge");
            assert_eq!(
                acc.raw,
                digest(algorithm, b"12345678").raw,
                "{algorithm:?} merging {} and {} bytes",
                first.len(),
                second.len()
            );
        }
    }
}

#[test]
fn a_hash_of_a_type_that_cannot_be_merged_is_refused() {
    let mut acc = digest(CHECKSUM_SHA256, b"a");
    let error = acc.add_part(digest(CHECKSUM_SHA256, b"b"), 1).expect_err("SHA256 has no merge rule");
    assert_eq!(error.to_string(), "checksum type cannot be merged");
}

#[test]
fn two_different_algorithms_are_refused() {
    let mut acc = digest(CHECKSUM_CRC32, b"a");
    let error = acc.add_part(digest(CHECKSUM_CRC32_C, b"a"), 1).expect_err("CRC32 and CRC32C are different algorithms");
    assert_eq!(error.to_string(), "checksum type does not match got CRC32 and CRC32C");
}

#[test]
fn the_first_part_seeds_the_accumulator_even_when_it_hashed_no_content() {
    let mut acc = Checksum { type_: CHECKSUM_CRC32, ..Default::default() };
    acc.add_part(digest(CHECKSUM_CRC32, b""), 0).expect("an empty object still has a digest");
    assert_eq!(acc.raw, digest(CHECKSUM_CRC32, b"").raw, "the accumulator holds the digest of zero bytes");
    assert_eq!(acc.encoded, digest(CHECKSUM_CRC32, b"").encoded);

    acc.add_part(digest(CHECKSUM_CRC32, b""), 0).expect("appending zero bytes is allowed");
    assert_eq!(acc.raw, digest(CHECKSUM_CRC32, b"").raw, "zero appended bytes change nothing");
}

#[test]
fn an_invalid_accumulator_or_part_is_refused_before_any_merging() {
    let broken_part = Checksum { type_: CHECKSUM_CRC32, encoded: "AAA=".into(), raw: vec![1, 2, 3], want_parts: 0 };

    let mut broken_acc = Checksum { type_: CHECKSUM_CRC32, encoded: "AAA=".into(), raw: vec![1, 2, 3], want_parts: 0 };
    let error = broken_acc.add_part(digest(CHECKSUM_CRC32, b"ab"), 2).expect_err("three bytes are not a CRC32");
    assert_eq!(error.to_string(), "invalid base checksum");

    let mut acc = digest(CHECKSUM_CRC32, b"ab");
    let error = acc.add_part(broken_part, 2).expect_err("the part digest is the wrong length");
    assert_eq!(error.to_string(), "invalid part checksum");
}

#[test]
fn a_stored_type_with_two_base_algorithms_has_no_merge_rule() {
    let mut acc = Checksum { type_: CHECKSUM_CRC32 | CHECKSUM_SHA256, encoded: "y/Q5Jg==".into(), raw: vec![0xcb, 0xf4, 0x39, 0x26], want_parts: 0 };
    let error = acc.add_part(digest(CHECKSUM_CRC32, b"ab"), 2).expect_err("the base type is ambiguous");
    assert_eq!(error.to_string(), "unknown checksum type: CRC32");
}

#[test]
fn validated_parts_accumulate_exactly_like_add_part() {
    for algorithm in ALGORITHMS {
        let kind = algorithm | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART | CHECKSUM_FULL_OBJECT;
        let mut checked = Checksum { type_: kind, ..Default::default() };
        let mut validated = checked.clone();
        let mut contents: Vec<u8> = Vec::new();

        for bytes in [b"".as_slice(), b"1234", b"56789", b""] {
            let part = new_checksum_string(&algorithm.string(), &digest(algorithm, bytes).encoded).expect("a validated part");
            validated.add_validated_crc_part(&part, bytes.len() as i64);
            checked.add_part(part.clone(), bytes.len() as i64).expect("the same part merges for the checked accumulator");
            contents.extend_from_slice(bytes);

            assert_eq!(validated, checked, "{algorithm:?} after a {} byte part", bytes.len());
            assert_eq!(validated.raw, digest(algorithm, &contents).raw, "the accumulator is the whole object digest");
            assert_eq!(validated.encoded, digest(algorithm, &contents).encoded);
        }
    }
}

#[test]
fn combining_with_a_non_positive_length_leaves_the_first_crc_alone() {
    assert_eq!(crc32_combine(CRC32_IEEE, 0xcbf43926, 0x12345678, 0), 0xcbf43926);
    assert_eq!(crc32_combine(CRC32_IEEE, 0xcbf43926, 0x12345678, -4), 0xcbf43926, "a negative length is refused too");
    assert_eq!(crc64_combine(CRC64_NVME_POLYNOMIAL.reverse_bits(), 0xae8b14860a799888, 7, 0), 0xae8b14860a799888);
}

#[test]
fn the_combine_of_a_known_split_reproduces_the_whole_digest() {
    let combined = crc32_combine(CRC32_IEEE, crc1_of(b"12345"), crc1_of(b"6789"), 4);
    assert_eq!(combined, crc1_of(b"123456789"), "merging the two parts gives the whole digest");
    assert_ne!(combined, crc1_of(b"12345"));

    let nvme = crc64_combine(CRC64_NVME_POLYNOMIAL.reverse_bits(), crc64_of(b"12345"), crc64_of(b"6789"), 4);
    assert_eq!(nvme, crc64_of(b"123456789"));
    assert_eq!(nvme, 0xae8b14860a799888, "the CRC-64/NVME check value of 123456789");
}

fn crc1_of(content: &[u8]) -> u32 {
    u32::from_be_bytes(<[u8; 4]>::try_from(digest(CHECKSUM_CRC32, content).raw).expect("four bytes"))
}

fn crc64_of(content: &[u8]) -> u64 {
    u64::from_be_bytes(<[u8; 8]>::try_from(digest(CHECKSUM_CRC64_NVME, content).raw).expect("eight bytes"))
}

#[test]
fn gf2_matrix_times_xors_the_rows_selected_by_the_bits_of_the_vector() {
    let matrix = [0b0101u64, 0b0011, 0b1000];
    assert_eq!(gf2_matrix_times(&matrix, 0), 0, "no bit selects no row");
    assert_eq!(gf2_matrix_times(&matrix, 0b001), matrix[0]);
    assert_eq!(gf2_matrix_times(&matrix, 0b010), matrix[1]);
    assert_eq!(gf2_matrix_times(&matrix, 0b101), matrix[0] ^ matrix[2]);
    assert_eq!(gf2_matrix_times(&matrix, 0b111), matrix[0] ^ matrix[1] ^ matrix[2]);
}

#[test]
fn gf2_matrix_square_multiplies_the_matrix_by_itself() {
    let identity = [1u64, 2];
    let mut square = [0u64; 2];
    gf2_matrix_square(&mut square, &identity);
    assert_eq!(square, identity, "the identity squared is the identity");

    let matrix = [3u64, 2];
    let mut square = [0u64; 2];
    gf2_matrix_square(&mut square, &matrix);
    assert_eq!(square, [1, 2], "row 0 selects both rows, row 1 selects itself");
}

#[test]
fn the_zeros_operators_apply_two_and_four_zero_bits() {
    let (even, odd) = zeros_operators(u64::from(CRC32_IEEE), 32);
    assert_eq!((even.len(), odd.len()), (32, 32));

    let one_zero_bit = |crc: u64| if crc & 1 == 1 { (crc >> 1) ^ u64::from(CRC32_IEEE) } else { crc >> 1 };
    for crc in [0u64, 1, 0x8000_0000, 0xcbf43926] {
        let mut two = crc;
        for _ in 0..2 {
            two = one_zero_bit(two);
        }
        assert_eq!(gf2_matrix_times(&even, crc), two, "even applies two zero bits to {crc:#x}");

        let mut four = crc;
        for _ in 0..4 {
            four = one_zero_bit(four);
        }
        assert_eq!(gf2_matrix_times(&odd, crc), four, "odd applies four zero bits to {crc:#x}");
    }

    let (even64, odd64) = zeros_operators(CRC64_NVME_POLYNOMIAL.reverse_bits(), 64);
    assert_eq!((even64.len(), odd64.len()), (64, 64));
    let nvme_zero_bit = |crc: u64| if crc & 1 == 1 { (crc >> 1) ^ CRC64_NVME_POLYNOMIAL.reverse_bits() } else { crc >> 1 };
    let mut four = 0xae8b14860a799888u64;
    for _ in 0..4 {
        four = nvme_zero_bit(four);
    }
    assert_eq!(gf2_matrix_times(&odd64, 0xae8b14860a799888), four, "the 64 bit operator for four zero bits");
    assert_ne!(even64, odd64, "two zero bits are not four zero bits");
}

#[test]
fn apply_zeros_applies_the_operator_only_for_a_set_low_bit() {
    let (even, _odd) = zeros_operators(u64::from(CRC32_IEEE), 32);
    let mut crc = 0xcbf43926u64;
    let mut len2 = 0b101i64;
    assert!(!apply_zeros(&even, &mut crc, &mut len2), "two bits are left");
    assert_eq!(len2, 0b10);
    assert_eq!(crc, gf2_matrix_times(&even, 0xcbf43926), "the set low bit applied the operator");

    let mut unchanged = 0xcbf43926u64;
    let mut len2 = 0b10i64;
    assert!(!apply_zeros(&even, &mut unchanged, &mut len2), "the shifted length still holds a bit");
    assert_eq!(unchanged, 0xcbf43926, "a clear low bit leaves the crc alone");
    assert_eq!(len2, 1);

    assert!(apply_zeros(&even, &mut unchanged, &mut len2), "the last bit was consumed");
    assert_eq!(len2, 0);
}

#[test]
fn crc_combine_xors_the_second_crc_after_applying_the_zeros() {
    assert_eq!(crc_combine(u64::from(CRC32_IEEE), 32, 0, 0, 1), 0, "two empty crcs stay empty");
    assert_eq!(crc_combine(u64::from(CRC32_IEEE), 32, 0xcbf43926, 0x12345678, 0), 0xcbf43926, "a zero length part returns the first crc");
    assert_eq!(crc_combine(u64::from(CRC32_IEEE), 32, 0xcbf43926, 0x12345678, -4), 0xcbf43926, "a negative length is refused");

    let combined = crc_combine(u64::from(CRC32_IEEE), 32, u64::from(crc1_of(b"12345")), u64::from(crc1_of(b"6789")), 4);
    assert_eq!(u32::try_from(combined).expect("a 32 bit crc"), crc1_of(b"123456789"));

    let castagnoli = crc_combine(u64::from(CRC32_CASTAGNOLI), 32, u64::from(crc32c_of(b"12345")), u64::from(crc32c_of(b"6789")), 4);
    assert_eq!(u32::try_from(castagnoli).expect("a 32 bit crc"), crc32c_of(b"123456789"));
}

fn crc32c_of(content: &[u8]) -> u32 {
    u32::from_be_bytes(<[u8; 4]>::try_from(digest(CHECKSUM_CRC32_C, content).raw).expect("four bytes"))
}