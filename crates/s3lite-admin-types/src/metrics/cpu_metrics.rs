use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;

// CPUMetrics contains metrics for CPU.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CPUMetrics {
    // Time these metrics were collected
    #[serde(rename = "collected", default)]
    pub collected_at: Timestamp,

    // Times Stat
    #[serde(rename = "timesStat", default)]
    pub times_stat: Option<TimesStat>,

    // Load Stat
    #[serde(rename = "loadStat", default)]
    pub load_stat: Option<AvgStat>,

    // CPU Count
    #[serde(rename = "cpuCount", default)]
    pub cpu_count: i32,
}

impl CPUMetrics {
// Merge other into 'm'.
    pub fn merge(&mut self, other: &CPUMetrics) {
        if self.collected_at < other.collected_at {
            self.collected_at = other.collected_at;
        }
        match (self.times_stat.as_mut(), &other.times_stat) {
            (_, None) => {}
            (None, Some(other_times)) => self.times_stat = Some(other_times.clone()),
            (Some(times), Some(other_times)) => {
                times.user += other_times.user;
                times.system += other_times.system;
                times.idle += other_times.idle;
                times.nice += other_times.nice;
                times.iowait += other_times.iowait;
                times.irq += other_times.irq;
                times.softirq += other_times.softirq;
                times.steal += other_times.steal;
                times.guest += other_times.guest;
                times.guest_nice += other_times.guest_nice;
            }
        }
        match (self.load_stat.as_mut(), &other.load_stat) {
            (_, None) => {}
            (None, Some(other_load)) => self.load_stat = Some(other_load.clone()),
            (Some(load), Some(other_load)) => {
                load.load1 += other_load.load1;
                load.load5 += other_load.load5;
                load.load15 += other_load.load15;
            }
        }
        self.cpu_count += other.cpu_count;
    }
}
