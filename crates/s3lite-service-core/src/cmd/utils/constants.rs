use crate::prelude::*;
use crate::domain::kernel::units;

// http://docs.aws.amazon.com/AmazonS3/latest/dev/UploadingObjects.html

// Maximum object size per PUT request is 5TB.
// This is a divergence from S3 limit on purpose to support
// use cases where users are going to upload large files
// using 'curl' and presigned URL.
pub const GLOBAL_MAX_OBJECT_SIZE: i64 = 5 * units::TIB;

pub const GLOBAL_MIN_PART_SIZE: i64 = 5 * units::MIB;

// Default values for dial timeout
pub const DEFAULT_DIAL_TIMEOUT: Duration = Duration::from_secs(5);
