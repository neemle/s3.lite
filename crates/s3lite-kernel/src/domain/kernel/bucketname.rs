//! Bucket-name validation (S3 bucket naming rules), shared by the S3 client, the object layer and the HTTP
//! middleware, so that none of them needs the S3 client crate just to validate a name.
//!
//! Two rule sets exist, both with a length of 3..=63 bytes, no IP-address look-alikes and no `..`, `.-` or `-.`:
//!
//! * basic ([`validate`]): `[A-Za-z0-9][A-Za-z0-9.\-_:]{1,61}[A-Za-z0-9]` (what the server accepts for existing buckets);
//! * strict ([`validate_strict`]): `[a-z0-9][a-z0-9.\-]{1,61}[a-z0-9]` (what is accepted when a bucket is created).
//!
//! The error texts are part of the contract: they are what the S3 client reports for an invalid name. The
//! reference-spelled wrappers ([`CheckValidBucketName`] and friends) keep the ported call sites unchanged.
#![warn(unused_must_use)]

use super::objnames::SLASH_SEPARATOR;
use super::sysdirs::SysDirs;
use super::vendor::{self, Vendor};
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

pub fn check_valid_bucket_name(bucket_name: &str) -> anyhow::Result<()> {
    validate(bucket_name).map_err(Into::into)
}

pub fn check_valid_bucket_name_strict(bucket_name: &str) -> anyhow::Result<()> {
    validate_strict(bucket_name).map_err(Into::into)
}

pub fn is_valid_bucket_name(bucket_name: &str) -> bool {
    is_valid(bucket_name)
}

pub fn is_valid_bucket_name_strict(bucket_name: &str) -> bool {
    is_valid_strict(bucket_name)
}

// Ignores all reserved bucket names or invalid bucket names.
pub fn is_reserved_or_invalid_bucket(bucket_entry: &str, strict: bool, sys_dirs: &SysDirs) -> bool {
    if bucket_entry.is_empty() {
        return true;
    }

    let bucket_entry = bucket_entry.strip_suffix(SLASH_SEPARATOR).unwrap_or(bucket_entry);
    if strict {
        if validate_strict(bucket_entry).is_err() {
            return true;
        }
    } else if validate(bucket_entry).is_err() {
        return true;
    }
    // Both are asked (no short circuit): the meta bucket starts with a dot, no valid bucket name, so the checks above
    // have refused it already and only the reserved bucket is left to tell. The reserved bucket is the one of the volume that is
    // open, which is not that of the profile when the profile has fallen back to the native volume.
    is_sys_meta_bucket(sys_dirs, bucket_entry) | sys_dirs.reserves(bucket_entry)
}

// Returns true if input bucket is the system directory of this deployment (the reserved meta bucket).
pub fn is_sys_meta_bucket(sys_dirs: &SysDirs, bucket_name: &str) -> bool {
    bucket_name == sys_dirs.meta()
}

/// Whether `bucket_name` is the bucket a server of `vendor` reserves for itself on a volume: the name of the vendor. This is the
/// stored reservation, which follows the persisted profile; the root of the
/// control-plane routes (`SYS_RESERVED_BUCKET_PATH`) is a name on the wire and does not decide what a volume holds, so a
/// bucket that merely has the name of that root is a bucket like any other.
pub fn is_reserved_bucket_of(vendor: &Vendor, bucket_name: &str) -> bool {
    bucket_name == vendor.name()
}

/// [`is_reserved_bucket_of`] for the vendor name of this process.
pub fn is_sys_reserved_bucket(bucket_name: &str) -> bool {
    is_reserved_bucket_of(vendor::active(), bucket_name)
}
