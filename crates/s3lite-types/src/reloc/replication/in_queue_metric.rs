use crate::reloc::replication::timed::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use std::sync::atomic::{AtomicU64, Ordering};
use parking_lot::Mutex;
use regex::Regex;
use s3lite_kernel::domain::kernel::units;
use s3lite_bucket_rules::domain::bucket_rules::replication;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use crate::reloc::replication::q_stat::QStat;

// InQueueMetric holds queue stats for replication
// TODO(port): msgp short names (cq/aq/pq) are accepted as aliases only
#[derive(Default, Clone, Copy, Serialize, Deserialize)]
pub struct InQueueMetric {
    #[serde(rename = "curr", alias = "cq")]
    pub curr: QStat,
    #[serde(rename = "avg", alias = "aq")]
    pub avg: QStat,
    #[serde(rename = "max", alias = "pq")]
    pub max: QStat,
}

impl InQueueMetric {
pub fn merge(&self, other: InQueueMetric) -> InQueueMetric {
        let qm = self;
        InQueueMetric {
            curr: qm.curr.add(other.curr),
            avg: qm.avg.add(other.avg),
            max: qm.max.add(other.max),
        }
    }
}
