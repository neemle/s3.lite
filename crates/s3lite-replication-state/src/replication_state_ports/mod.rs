#![warn(unused_must_use)]
use super::*;
mod bucket_targets_impl;
mod replication_stats_impl;

s3lite_service_core::impl_hub_any!(BucketTargetSys, ReplicationStats);
