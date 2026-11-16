//! PORT OF go-src/internal/hash/errors.go (92 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::fmt;

// SHA256Mismatch - when content sha256 does not match with what was sent from client.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SHA256Mismatch {
    pub ExpectedSHA256: String,
    pub CalculatedSHA256: String,
}

impl SHA256Mismatch {
    pub fn Error(&self) -> String {
        "Bad sha256: Expected ".to_string() + &self.ExpectedSHA256 + " does not match calculated " + &self.CalculatedSHA256
    }
}
impl fmt::Display for SHA256Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for SHA256Mismatch {}

// BadDigest - Content-MD5 you specified did not match what we received.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BadDigest {
    pub ExpectedMD5: String,
    pub CalculatedMD5: String,
}

impl BadDigest {
    pub fn Error(&self) -> String {
        "Bad digest: Expected ".to_string() + &self.ExpectedMD5 + " does not match calculated " + &self.CalculatedMD5
    }
}
impl fmt::Display for BadDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for BadDigest {}

// SizeTooSmall reader size too small
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SizeTooSmall {
    pub Want: i64,
    pub Got: i64,
}

impl SizeTooSmall {
    pub fn Error(&self) -> String {
        format!("Size small: got {}, want {}", self.Got, self.Want)
    }
}
impl fmt::Display for SizeTooSmall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for SizeTooSmall {}

// SizeTooLarge reader size too large
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SizeTooLarge {
    pub Want: i64,
    pub Got: i64,
}

impl SizeTooLarge {
    pub fn Error(&self) -> String {
        format!("Size large: got {}, want {}", self.Got, self.Want)
    }
}
impl fmt::Display for SizeTooLarge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for SizeTooLarge {}

// SizeMismatch error size mismatch
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SizeMismatch {
    pub Want: i64,
    pub Got: i64,
}

impl SizeMismatch {
    pub fn Error(&self) -> String {
        format!("Size mismatch: got {}, want {}", self.Got, self.Want)
    }
}
impl fmt::Display for SizeMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for SizeMismatch {}

// ChecksumMismatch - when content checksum does not match with what was sent from client.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChecksumMismatch {
    // Algorithm carries the requested checksum type (e.g. "CRC32") so API
    // error rendering can name it, matching S3's wording.
    pub Algorithm: String,
    pub Want: String,
    pub Got: String,
}

impl ChecksumMismatch {
    pub fn Error(&self) -> String {
        "Bad checksum: Want ".to_string() + &self.Want + " does not match calculated " + &self.Got
    }
}
impl fmt::Display for ChecksumMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.Error())
    }
}
impl std::error::Error for ChecksumMismatch {}

// IsChecksumMismatch matches if 'err' is hash.ChecksumMismatch
pub fn IsChecksumMismatch(err: &Error) -> bool {
    // errors.As(err, &herr)
    s3lite_errkit::find::<_, ChecksumMismatch>(&err).is_some()
}
