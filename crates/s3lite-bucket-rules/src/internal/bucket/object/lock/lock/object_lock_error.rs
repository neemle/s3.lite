use crate::internal::bucket::object::lock::lock::ntp_clock::*;
use s3lite_time::Timestamp;
use crate::internal::bucket::object::lock::lock::utc_now_ntp;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::sync::LazyLock;
use crate::internal::{amztime, logger};
use crate::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::collections::HashMap;
use chrono::Utc;
use crate::internal::bucket::object::lock::lock::ntp_clock::utc_now_ntp;

// Object lock configuration and header failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ObjectLockError {
    /// Sentinel errors. Compare with `.to_string()`.
    /// ErrMalformedBucketObjectConfig -indicates that the bucket object lock config is malformed
    #[error("invalid bucket object lock config")]
    MalformedBucketObjectConfig,
    /// ErrInvalidRetentionDate - indicates that retention date needs to be in ISO 8601 format
    #[error("date must be provided in ISO 8601 format")]
    InvalidRetentionDate,
    /// ErrPastObjectLockRetainDate - indicates that retention date must be in the future
    #[error("the retain until date must be in the future")]
    PastObjectLockRetainDate,
    /// ErrUnknownWORMModeDirective - indicates that the retention mode is invalid
    #[error("unknown WORM mode directive")]
    UnknownWORMModeDirective,
    /// ErrObjectLockMissingContentMD5 - indicates missing Content-MD5 header for put object requests with locking
    #[error("content-MD5 HTTP header is required for Put Object requests with Object Lock parameters")]
    ObjectLockMissingContentMD5,
    /// ErrObjectLockInvalidHeaders indicates that object lock headers are missing
    #[error("x-amz-object-lock-retain-until-date and x-amz-object-lock-mode must both be supplied")]
    ObjectLockInvalidHeaders,
    /// ErrMalformedXML - generic error indicating malformed XML
    #[error("the XML you provided was not well-formed or did not validate against our published schema")]
    MalformedXML,
}
