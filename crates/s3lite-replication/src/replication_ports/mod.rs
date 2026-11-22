//! The forwarding implementations of the narrow ports declared in the core (`s3lite_service_core::cmd::hub_ports`) on the
//! replication types, and the typed accessors the crate's own code and the inbound adapters use to reach the concrete
//! types behind the process-state slots.
#![warn(unused_must_use)]
use super::*;

mod bucket_targets_impl;
mod replication_pool_impl;
mod replication_stats_impl;
mod slots;
pub use slots::*;

s3lite_service_core::impl_hub_any!(BucketTargetSys, ReplicationStats, ReplicationPool);
