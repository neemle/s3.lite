use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};
use crate::types::bucket_lookup_type::BucketLookupType;
use crate::types::replication_status::ReplicationStatus;

// ---------------------------------------------------------------------------------------------
// Package level knobs.

/// DefaultMaxRetry is the maximum number of attempts of a client that sets no `MaxRetries` (Go: the package
/// variable `MaxRetry`, which the server lowered to 1 for the whole process; here the server passes `NoRetries`
/// in the options of every client it creates).
pub(crate) const DEFAULT_MAX_RETRY: i32 = 10;

/// NoRetries is the `MaxRetries` of a client whose operations shall be performed only once.
pub const NO_RETRIES: i32 = 1;

pub(crate) const ABS_MIN_PART_SIZE: i64 = 1024 * 1024 * 5;

pub(crate) const MIN_PART_SIZE: i64 = 1024 * 1024 * 16;

pub(crate) const MAX_PARTS_COUNT: i64 = 10000;

pub(crate) const MAX_MULTIPART_PUT_OBJECT_SIZE: i64 = 1024 * 1024 * 1024 * 1024 * 5;

pub const BUCKET_LOOKUP_AUTO: BucketLookupType = BucketLookupType(0);

pub const BUCKET_LOOKUP_DNS: BucketLookupType = BucketLookupType(1);

pub const BUCKET_LOOKUP_PATH: BucketLookupType = BucketLookupType(2);

pub const REPLICATION_STATUS_REPLICA: ReplicationStatus = ReplicationStatus(Cow::Borrowed("REPLICA"));
