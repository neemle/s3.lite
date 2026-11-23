//! The wording of the typed causes a verifying reader reports: clients and logs see these texts.
use s3lite_hash::internal::etag::{ETag, VerifyError};
use anyhow::anyhow;
use s3lite_hash::internal::hash::{
    BadDigest, ChecksumMismatch, InvalidChecksumError, SHA256Mismatch, SizeMismatch, SizeTooLarge,
    SizeTooSmall, is_checksum_mismatch,
};
use base64::Engine as _;

#[test]
fn every_cause_reads_as_a_sentence() {
    let texts = [
        (SHA256Mismatch { expected_sha256: "aa".into(), calculated_sha256: "bb".into() }.to_string(), "Bad sha256: Expected aa does not match calculated bb"),
        (BadDigest { expected_md5: "aa".into(), calculated_md5: "bb".into() }.to_string(), "Bad digest: Expected aa does not match calculated bb"),
        (SizeTooSmall { want: 10, got: 3 }.to_string(), "Size small: got 3, want 10"),
        (SizeTooLarge { want: 3, got: 10 }.to_string(), "Size large: got 10, want 3"),
        (SizeMismatch { want: 3, got: 4 }.to_string(), "Size mismatch: got 4, want 3"),
        (ChecksumMismatch { algorithm: "CRC32".into(), want: "AA==".into(), got: "BB==".into() }.to_string(), "Bad checksum: Want AA== does not match calculated BB=="),
        (VerifyError { expected: ETag(vec![0xab; 16]), computed: ETag(vec![0xcd; 16]) }.to_string(), concat!("etag: expected ETag \"", "abababababababababababababababab", "\" does not match computed ETag \"", "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd", "\"")),
        (InvalidChecksumError.to_string(), "invalid checksum"),
    ];
    for (got, want) in texts {
        assert_eq!(got, want);
    }
}

#[test]
fn a_checksum_mismatch_is_found_through_the_error_chain() {
    let wrapped = anyhow::Error::new(ChecksumMismatch::default()).context("complete multipart upload");
    assert!(is_checksum_mismatch(&wrapped));
    assert!(!is_checksum_mismatch(&anyhow::anyhow!("something else")));
}
