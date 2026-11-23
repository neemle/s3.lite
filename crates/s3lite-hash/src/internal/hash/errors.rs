//! The typed causes a verifying reader reports (inside `io::Error` or `anyhow::Error`).
#![warn(unused_must_use)]
use crate::prelude::Error;
use base64::Engine as _;

// SHA256Mismatch - when content sha256 does not match with what was sent from client.
#[derive(Clone, Debug, Default, PartialEq, thiserror::Error)]
#[error("Bad sha256: Expected {expected_sha256} does not match calculated {calculated_sha256}")]
pub struct SHA256Mismatch {
    pub expected_sha256: String,
    pub calculated_sha256: String,
}

// BadDigest - Content-MD5 you specified did not match what we received.
#[derive(Clone, Debug, Default, PartialEq, thiserror::Error)]
#[error("Bad digest: Expected {expected_md5} does not match calculated {calculated_md5}")]
pub struct BadDigest {
    pub expected_md5: String,
    pub calculated_md5: String,
}

// SizeTooSmall reader size too small
#[derive(Clone, Debug, Default, PartialEq, thiserror::Error)]
#[error("Size small: got {got}, want {want}")]
pub struct SizeTooSmall {
    pub want: i64,
    pub got: i64,
}

// SizeTooLarge reader size too large
#[derive(Clone, Debug, Default, PartialEq, thiserror::Error)]
#[error("Size large: got {got}, want {want}")]
pub struct SizeTooLarge {
    pub want: i64,
    pub got: i64,
}

// SizeMismatch error size mismatch
#[derive(Clone, Debug, Default, PartialEq, thiserror::Error)]
#[error("Size mismatch: got {got}, want {want}")]
pub struct SizeMismatch {
    pub want: i64,
    pub got: i64,
}

// ChecksumMismatch - when content checksum does not match with what was sent from client.
#[derive(Clone, Debug, Default, PartialEq, thiserror::Error)]
#[error("Bad checksum: Want {want} does not match calculated {got}")]
pub struct ChecksumMismatch {
    // Algorithm carries the requested checksum type (e.g. "CRC32") so API
    // error rendering can name it, matching S3's wording.
    pub algorithm: String,
    pub want: String,
    pub got: String,
}

// IsChecksumMismatch matches if 'err' is hash.ChecksumMismatch
pub fn is_checksum_mismatch(err: &Error) -> bool {
    s3lite_errkit::find::<_, ChecksumMismatch>(err).is_some()
}
