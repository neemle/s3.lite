use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use crate::prelude::*;
use std::sync::LazyLock;

// s3.lite configuration related constants.

pub const GLOBAL_SRV_DEFAULT_PORT: &str = "9000";

pub const GLOBAL_SRV_DEFAULT_REGION: &str = "";

// This is a sha256 output of ``arn:aws:iam::s3.lite:user/admin``,
// this is kept in present form to be compatible with S3 owner ID
// requirements -
//
// ```
//    The canonical user ID is the Amazon S3–only concept.
//    It is 64-character obfuscated version of the account ID.
// ```
// http://docs.aws.amazon.com/AmazonS3/latest/dev/example-walkthroughs-managing-access-example4.html
pub const GLOBAL_SRV_DEFAULT_OWNER_ID: &str = "02d6176db174dc93cb1b899f7c6078f08654445fe8cf1b6ce98d8855f66bdbf4";

pub const GLOBAL_DIR_SUFFIX_WITH_SLASH: &str = "__XLDIR__/";

// globalDirSuffix + slashSeparator

// Add new global values here.


// The maximum allowed time difference between the incoming request
// date and server date during signature verification.
pub const GLOBAL_MAX_SKEW_TIME: Duration = Duration::from_secs(15 * 60);

// 15 minutes skew allowed.



// Refresh interval to update in-memory iam config cache.
pub const GLOBAL_REFRESH_IAM_INTERVAL: Duration = Duration::from_secs(10 * 60);

// Maximum size of default bucket encryption configuration allowed
pub const MAX_BUCKET_SSE_CONFIG_SIZE: i64 = 1 * (1 << 20);

// diskFillFraction is the fraction of a disk we allow to be filled.
pub const DISK_FILL_FRACTION: f64 = 0.99;

// diskReserveFraction is the fraction of a disk where we will fill other server pools first.
// If all pools reach this, we will use all pools with regular placement.
pub const DISK_RESERVE_FRACTION: f64 = 0.15;

// diskAssumeUnknownSize is the size to assume when an unknown size upload is requested.
pub const DISK_ASSUME_UNKNOWN_SIZE: i64 = 1 << 30;

// diskMinInodes is the minimum number of inodes we want free on a disk to perform writes.
pub const DISK_MIN_INODES: i64 = 1000;

// Some standard object extensions which we strictly dis-allow for compression.
pub static STANDARD_EXCLUDE_COMPRESS_EXTENSIONS: LazyLock<Vec<String>> = LazyLock::new(|| [".gz", ".bz2", ".rar", ".zip", ".7z", ".xz", ".mp4", ".mkv", ".mov", ".jpg", ".png", ".gif"].iter().map(std::string::ToString::to_string).collect());

// Some standard content-types which we strictly dis-allow for compression.
pub static STANDARD_EXCLUDE_COMPRESS_CONTENT_TYPES: LazyLock<Vec<String>> = LazyLock::new(|| ["video/*", "audio/*", "application/zip", "application/x-gzip", "application/x-zip-compressed", "application/x-compress", "application/x-spoon"].iter().map(std::string::ToString::to_string).collect());

// Used for collecting stats for netperf
pub static GLOBAL_NET_PERF_MIN_DURATION: Duration = Duration::from_secs(10);

pub static GLOBAL_OBJECT_PERF_BUCKET: Ident = Ident::name("-perf-test-tmp-bucket");

pub static GLOBAL_OBJECT_PERF_USER_METADATA: Ident = Ident::amz_meta("Object-Perf");

#[cfg(test)]
#[path = "compression_defaults_tests.rs"]
mod compression_defaults_tests;
