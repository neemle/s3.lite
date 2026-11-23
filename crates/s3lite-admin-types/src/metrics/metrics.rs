use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;
use crate::metrics::opt_merge::{merge_opt, merge_opt_new};
use crate::metrics::runtime_metrics::RuntimeMetrics;
use crate::metrics::scanner_metrics::ScannerMetrics;
use crate::metrics::disk_metric::DiskMetric;
use crate::metrics::os_metrics::OSMetrics;
use crate::metrics::batch_job_metrics::BatchJobMetrics;
use crate::metrics::site_resync_metrics::SiteResyncMetrics;
use crate::metrics::net_metrics::NetMetrics;
use crate::metrics::mem_metrics::MemMetrics;
use crate::metrics::cpu_metrics::CPUMetrics;
use crate::metrics::rpc_metrics::RPCMetrics;

// Metrics contains all metric types.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Metrics {
    #[serde(rename = "scanner", default, skip_serializing_if = "Option::is_none")]
    pub scanner: Option<ScannerMetrics>,
    #[serde(rename = "disk", default, skip_serializing_if = "Option::is_none")]
    pub disk: Option<DiskMetric>,
    #[serde(rename = "os", default, skip_serializing_if = "Option::is_none")]
    pub os: Option<OSMetrics>,
    #[serde(rename = "batchJobs", default, skip_serializing_if = "Option::is_none")]
    pub batch_jobs: Option<BatchJobMetrics>,
    #[serde(rename = "siteResync", default, skip_serializing_if = "Option::is_none")]
    pub site_resync: Option<SiteResyncMetrics>,
    #[serde(rename = "net", default, skip_serializing_if = "Option::is_none")]
    pub net: Option<NetMetrics>,
    #[serde(rename = "mem", default, skip_serializing_if = "Option::is_none")]
    pub mem: Option<MemMetrics>,
    #[serde(rename = "cpu", default, skip_serializing_if = "Option::is_none")]
    pub cpu: Option<CPUMetrics>,
    #[serde(rename = "rpc", default, skip_serializing_if = "Option::is_none")]
    pub rpc: Option<RPCMetrics>,
    #[serde(rename = "go", default, skip_serializing_if = "Option::is_none")]
    pub go: Option<RuntimeMetrics>,
}

impl Metrics {
// Merge other into r.
    pub fn merge(&mut self, other: &Metrics) {
        merge_opt(&mut self.scanner, &other.scanner, ScannerMetrics::merge);
        merge_opt(&mut self.disk, &other.disk, DiskMetric::merge);
        merge_opt(&mut self.os, &other.os, super::OSMetrics::merge);
        merge_opt(&mut self.batch_jobs, &other.batch_jobs, super::BatchJobMetrics::merge);
        merge_opt(&mut self.site_resync, &other.site_resync, super::SiteResyncMetrics::merge);
        merge_opt_new(&mut self.net, &other.net, super::NetMetrics::merge);
        merge_opt(&mut self.mem, &other.mem, super::MemMetrics::merge);
        merge_opt(&mut self.cpu, &other.cpu, super::CPUMetrics::merge);
        merge_opt_new(&mut self.rpc, &other.rpc, super::RPCMetrics::merge);
        merge_opt(&mut self.go, &other.go, RuntimeMetrics::merge);
    }
}
