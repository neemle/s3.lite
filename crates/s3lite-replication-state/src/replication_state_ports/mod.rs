#![warn(unused_must_use)]
use crate::bucket_replication_stats::ReplicationStats;
use crate::bucket_targets::BucketTargetSys;
use base64::Engine as _;
mod bucket_targets_impl;
mod replication_stats_impl;

s3lite_service_core::impl_hub_any!(BucketTargetSys, ReplicationStats);
