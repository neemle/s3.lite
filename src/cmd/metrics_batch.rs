//! PORT OF go-src/cmd/metrics-batch.go (78 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::madmin;

// TODO(port): Go embeds madmin.RealtimeMetrics (JSON-inlined); `aggregated`/`by_host` of the embedded struct are
// shadowed by the outer fields in Go. Embedded fields are kept as flattened members and accessed explicitly.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct realtimeMetrics {
    #[serde(flatten)]
    pub RealtimeMetrics: madmin::RealtimeMetrics,
    #[serde(rename = "aggregated")]
    pub Aggregated: realtimeMetricGroups,
    #[serde(rename = "by_host", default, skip_serializing_if = "HashMap::is_empty")]
    pub ByHost: HashMap<String, realtimeMetricGroups>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct realtimeMetricGroups {
    #[serde(flatten)]
    pub Metrics: madmin::Metrics,
    #[serde(rename = "batchJobs", default, skip_serializing_if = "Option::is_none")]
    pub BatchJobs: Option<batchJobMetricsReport>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct batchJobMetricsReport {
    #[serde(rename = "collected")]
    pub CollectedAt: crate::domain::kernel::gotime::Time,
    pub Jobs: HashMap<String, batchJobStatusMetric>,
}

impl realtimeMetrics {
    pub fn Merge(&mut self, other: Option<&realtimeMetrics>) {
        let metrics = self;
        let other = match other {
            None => return,
            Some(o) => o,
        };
        metrics.RealtimeMetrics.Merge(&other.RealtimeMetrics);
        metrics.Aggregated.Metrics.Merge(&other.Aggregated.Metrics);
        if other.Aggregated.BatchJobs.is_some() {
            if metrics.Aggregated.BatchJobs.is_none() {
                metrics.Aggregated.BatchJobs = Some(batchJobMetricsReport { Jobs: HashMap::new(), ..Default::default() });
            }
            let jobs = metrics.Aggregated.BatchJobs.as_mut().unwrap();
            let otherJobs = other.Aggregated.BatchJobs.as_ref().unwrap();
            if otherJobs.CollectedAt.After(jobs.CollectedAt) {
                jobs.CollectedAt = otherJobs.CollectedAt;
            }
            for (id, job) in otherJobs.Jobs.iter() {
                let replace = match jobs.Jobs.get(id) {
                    None => true,
                    Some(current) => job.JobMetric.LastUpdate >= current.JobMetric.LastUpdate,
                };
                if replace {
                    jobs.Jobs.insert(id.clone(), job.clone());
                }
            }
        }
        if other.ByHost.len() != 0 {
            // maps.Copy(metrics.ByHost, other.ByHost)
            for (k, v) in other.ByHost.iter() {
                metrics.ByHost.insert(k.clone(), v.clone());
            }
        }
    }
}

impl realtimeMetricGroups {
    pub fn legacy(&self) -> madmin::Metrics {
        let metrics = self;
        let mut out = metrics.Metrics.clone();
        if let Some(bj) = &metrics.BatchJobs {
            let mut b = madmin::BatchJobMetrics {
                CollectedAt: bj.CollectedAt,
                Jobs: HashMap::with_capacity(bj.Jobs.len()),
                ..Default::default()
            };
            for (id, job) in bj.Jobs.iter() {
                b.Jobs.insert(id.clone(), job.JobMetric.clone());
            }
            out.BatchJobs = Some(b);
        }
        out
    }
}

impl realtimeMetrics {
    pub fn legacy(&self) -> madmin::RealtimeMetrics {
        let metrics = self;
        let mut out = metrics.RealtimeMetrics.clone();
        out.Aggregated = metrics.Aggregated.legacy();
        // Go: if metrics.ByHost != nil
        if !metrics.ByHost.is_empty() {
            out.ByHost = HashMap::with_capacity(metrics.ByHost.len());
            for (host, groups) in metrics.ByHost.iter() {
                out.ByHost.insert(host.clone(), groups.legacy());
            }
        }
        out
    }
}
