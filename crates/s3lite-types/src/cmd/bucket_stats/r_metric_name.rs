use s3lite_time::Timestamp;
use crate::domain::types::last_minute::{LastMinuteHistogram, size_tag_to_string};
use crate::reloc::replication::{
    ActiveWorkerStat, InQueueMetric, MIN_LARGE_OBJ_SIZE, RTimedMetrics, ReplicationLastHour,
    ReplicationLastMinute, ReplicationMRFStats, XferStats,
};
use s3lite_admin_types::ProxyMetric;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use crate::admin_types;

/// RMetricName - name of replication metric
pub type RMetricName = String;
