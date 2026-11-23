#![warn(unused_must_use)]
use crate::bucket_replication_stats::ReplicationStats;
use crate::bucket_targets::BucketTargetSys;
use crate::Engine as _;
use s3lite_erasure::prelude::Engine as _;
use s3lite_etcd::cmd::Engine as _;
use s3lite_ports::prelude::Engine as _;
use s3lite_service_core::prelude::Engine as _;
use s3lite_types::prelude::Engine as _;
use s3lite_xl_storage::prelude::Engine as _;
mod bucket_targets_impl;
mod replication_stats_impl;

s3lite_service_core::impl_hub_any!(BucketTargetSys, ReplicationStats);
