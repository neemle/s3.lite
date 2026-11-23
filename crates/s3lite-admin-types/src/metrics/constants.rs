use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;
use crate::metrics::metric_type::MetricType;

// MetricsNone indicates no metrics.
pub const METRICS_NONE: MetricType = MetricType(0);

// Go: one const block with `MetricsScanner MetricType = 1 << iota` (iota = 0 here: MetricsNone is declared in
// another block),
// so MetricsScanner is bit 0. the metrics call takes these bit values in `types=`.
pub const METRICS_SCANNER: MetricType = MetricType(1 << 0);

pub const METRICS_DISK: MetricType = MetricType(1 << 1);

pub const METRICS_OS: MetricType = MetricType(1 << 2);

pub const METRICS_BATCH_JOBS: MetricType = MetricType(1 << 3);

pub const METRICS_SITE_RESYNC: MetricType = MetricType(1 << 4);

pub const METRIC_NET: MetricType = MetricType(1 << 5);

pub const METRICS_MEM: MetricType = MetricType(1 << 6);

pub const METRICS_CPU: MetricType = MetricType(1 << 7);

pub const METRICS_RPC: MetricType = MetricType(1 << 8);

pub const METRICS_RUNTIME: MetricType = MetricType(1 << 9);

pub const METRICS_ALL: MetricType = MetricType((1 << 10) - 1);
