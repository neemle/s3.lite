use crate::common::*;
use s3lite_bucket_rules::internal::bucket::lifecycle::*;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_bucket_rules::internal::bucket::object::lock::{
    AMZ_OBJECT_LOCK_LEGAL_HOLD, AMZ_OBJECT_LOCK_MODE, AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE,
};
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_time::Timestamp;
use std::collections::HashMap;

pub(super) const NOW: fn() -> Timestamp = || at(2024, 6, 1, 0, 0);

pub(super) const ARN: &str = "arn:minio:replication::6f1c1e5d-9a0e-4cf1-a2f7-3a63b7d6f001:dest";
