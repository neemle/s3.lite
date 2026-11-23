use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;

// MetricType is a bitfield representation of different metric types.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MetricType(pub u64);

impl std::ops::BitOr for MetricType {
    type Output = MetricType;
    fn bitor(self, rhs: MetricType) -> MetricType {
        MetricType(self.0 | rhs.0)
    }
}

impl std::ops::BitAnd for MetricType {
    type Output = MetricType;
    fn bitand(self, rhs: MetricType) -> MetricType {
        MetricType(self.0 & rhs.0)
    }
}

impl std::ops::BitOrAssign for MetricType {
    fn bitor_assign(&mut self, rhs: MetricType) {
        self.0 |= rhs.0;
    }
}

impl From<u64> for MetricType {
    fn from(value: u64) -> Self {
        MetricType(value)
    }
}

impl MetricType {
// Contains returns whether m contains all of x.
    pub fn includes(&self, x: MetricType) -> bool {
        self.0 & x.0 == x.0
    }
}
