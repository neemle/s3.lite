//! Bucket-name validation (S3 bucket naming rules), shared by the S3 client, the object layer and the HTTP
//! middleware, so that none of them needs the S3 client crate just to validate a name.
//!
//! Two rule sets exist, both with a length of 3..=63 bytes, no IP-address look-alikes and no `..`, `.-` or `-.`:
//!
//! * basic ([`validate`]): `[A-Za-z0-9][A-Za-z0-9.\-_:]{1,61}[A-Za-z0-9]` (what the server accepts for existing buckets);
//! * strict ([`validate_strict`]): `[a-z0-9][a-z0-9.\-]{1,61}[a-z0-9]` (what is accepted when a bucket is created).
//!
//! The error texts are part of the contract: they are what the S3 client reports for an invalid name. The
//! Go-spelled wrappers ([`CheckValidBucketName`] and friends) keep the ported call sites unchanged.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

use regex::Regex;
use std::fmt;
use std::sync::LazyLock;

static IP_ADDRESS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+\.){3}\d+$").unwrap());
static VALID_BASIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9\.\-_:]{1,61}[A-Za-z0-9]$").unwrap());
static VALID_STRICT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9\.\-]{1,61}[a-z0-9]$").unwrap());

/// Why a bucket name was rejected. `Display` yields the message the S3 client has always reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BucketNameError {
    /// Empty or whitespace only.
    Empty,
    /// Fewer than 3 bytes.
    TooShort,
    /// More than 63 bytes.
    TooLong,
    /// Looks like a dotted-quad IP address (`192.168.1.1`).
    IpAddress,
    /// Contains `..`, `.-` or `-.`, or a character outside the allowed set, or starts/ends with a non-alphanumeric.
    InvalidCharacters,
}

impl fmt::Display for BucketNameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            BucketNameError::Empty => "Bucket name cannot be empty",
            BucketNameError::TooShort => "Bucket name cannot be shorter than 3 characters",
            BucketNameError::TooLong => "Bucket name cannot be longer than 63 characters",
            BucketNameError::IpAddress => "Bucket name cannot be an ip address",
            BucketNameError::InvalidCharacters => "Bucket name contains invalid characters",
        })
    }
}

impl std::error::Error for BucketNameError {}

fn check(name: &str, strict: bool) -> Result<(), BucketNameError> {
    if name.trim().is_empty() {
        return Err(BucketNameError::Empty);
    }
    if name.len() < 3 {
        return Err(BucketNameError::TooShort);
    }
    if name.len() > 63 {
        return Err(BucketNameError::TooLong);
    }
    if IP_ADDRESS.is_match(name) {
        return Err(BucketNameError::IpAddress);
    }
    if name.contains("..") || name.contains(".-") || name.contains("-.") {
        return Err(BucketNameError::InvalidCharacters);
    }
    let rule = if strict { &*VALID_STRICT } else { &*VALID_BASIC };
    if rule.is_match(name) {
        Ok(())
    } else {
        Err(BucketNameError::InvalidCharacters)
    }
}

/// Checks `name` against the basic rule set (upper case, `_` and `:` allowed).
pub fn validate(name: &str) -> Result<(), BucketNameError> {
    check(name, false)
}

/// Checks `name` against the strict rule set (DNS-style: lower case letters, digits, `.` and `-`).
pub fn validate_strict(name: &str) -> Result<(), BucketNameError> {
    check(name, true)
}

/// `true` when [`validate`] accepts `name`.
pub fn is_valid(name: &str) -> bool {
    validate(name).is_ok()
}

/// `true` when [`validate_strict`] accepts `name`.
pub fn is_valid_strict(name: &str) -> bool {
    validate_strict(name).is_ok()
}

/// Go spelling of [`validate`] (`s3utils.CheckValidBucketName`).
pub fn CheckValidBucketName(bucketName: &str) -> anyhow::Result<()> {
    validate(bucketName).map_err(Into::into)
}

/// Go spelling of [`validate_strict`] (`s3utils.CheckValidBucketNameStrict`).
pub fn CheckValidBucketNameStrict(bucketName: &str) -> anyhow::Result<()> {
    validate_strict(bucketName).map_err(Into::into)
}

/// Go spelling of [`is_valid`] (`s3utils.IsValidBucketName`).
pub fn IsValidBucketName(bucketName: &str) -> bool {
    is_valid(bucketName)
}

/// Go spelling of [`is_valid_strict`] (`s3utils.IsValidBucketNameStrict`).
pub fn IsValidBucketNameStrict(bucketName: &str) -> bool {
    is_valid_strict(bucketName)
}
