//! Items lowered out of `cmd/metrics_realtime` so that the crates form a DAG (services split, phase A).

use std::collections::HashSet;
use s3lite_time::Timestamp;
use s3lite_admin_types;
use s3lite_sysio::disk;
use s3lite_kernel::internal::net;
use s3lite_ctx::Ctx;
use super::host_stats;

#[derive(Clone, Default)]
pub struct CollectMetricsOpts {
    pub hosts: HashSet<String>,
    pub disks: HashSet<String>,
    pub job_id: String,
    pub dep_id: String,
}
