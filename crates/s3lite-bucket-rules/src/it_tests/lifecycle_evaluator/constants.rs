use crate::it_tests::common::*;
use s3lite_time::Timestamp;

pub(super) const NOW: fn() -> Timestamp = || at(2024, 6, 1, 0, 0);

pub(super) const ARN: &str = "arn:minio:replication::6f1c1e5d-9a0e-4cf1-a2f7-3a63b7d6f001:dest";
