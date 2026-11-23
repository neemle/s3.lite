use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;

// DiskIOStats contains IO stats of a single drive
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskIOStats {
    #[serde(rename = "read_ios", default)]
    pub read_i_os: u64,
    #[serde(rename = "read_merges", default)]
    pub read_merges: u64,
    #[serde(rename = "read_sectors", default)]
    pub read_sectors: u64,
    #[serde(rename = "read_ticks", default)]
    pub read_ticks: u64,
    #[serde(rename = "write_ios", default)]
    pub write_i_os: u64,
    #[serde(rename = "write_merges", default)]
    pub write_merges: u64,
    #[serde(rename = "wrte_sectors", default)]
    pub write_sectors: u64,
    #[serde(rename = "write_ticks", default)]
    pub write_ticks: u64,
    #[serde(rename = "current_ios", default)]
    pub current_i_os: u64,
    #[serde(rename = "total_ticks", default)]
    pub total_ticks: u64,
    #[serde(rename = "req_ticks", default)]
    pub req_ticks: u64,
    #[serde(rename = "discard_ios", default)]
    pub discard_i_os: u64,
    #[serde(rename = "discard_merges", default)]
    pub discard_merges: u64,
    #[serde(rename = "discard_secotrs", default)]
    pub discard_sectors: u64,
    #[serde(rename = "discard_ticks", default)]
    pub discard_ticks: u64,
    #[serde(rename = "flush_ios", default)]
    pub flush_i_os: u64,
    #[serde(rename = "flush_ticks", default)]
    pub flush_ticks: u64,
}

impl DiskIOStats {
pub(super) fn add(&mut self, other: &DiskIOStats) {
        self.read_i_os += other.read_i_os;
        self.read_merges += other.read_merges;
        self.read_sectors += other.read_sectors;
        self.read_ticks += other.read_ticks;
        self.write_i_os += other.write_i_os;
        self.write_merges += other.write_merges;
        self.write_sectors += other.write_sectors;
        self.write_ticks += other.write_ticks;
        self.current_i_os += other.current_i_os;
        self.total_ticks += other.total_ticks;
        self.req_ticks += other.req_ticks;
        self.discard_i_os += other.discard_i_os;
        self.discard_merges += other.discard_merges;
        self.discard_sectors += other.discard_sectors;
        self.discard_ticks += other.discard_ticks;
        self.flush_i_os += other.flush_i_os;
        self.flush_ticks += other.flush_ticks;
    }
}
