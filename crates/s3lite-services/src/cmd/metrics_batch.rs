//! PORT OF go-src/cmd/metrics-batch.go (78 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use crate::admin_types;

// Go embeds admin_types.RealtimeMetrics; the outer `aggregated` / `by_host` shadow the embedded ones (encoding/json keeps
// only the outermost field of a name), so the wire object is errors, hosts, by_disk, final (embedded, field order of
// the struct), then the outer aggregated and by_host. serde `flatten` would write `aggregated` twice and refuse to
// read it back.
#[derive(Clone, Default)]
pub struct RealtimeMetrics {
    pub realtime_metrics: admin_types::RealtimeMetrics,
    pub(crate) aggregated: RealtimeMetricGroups,
    pub by_host: HashMap<String, RealtimeMetricGroups>,
}

#[derive(Serialize)]
#[serde(rename = "realtimeMetricsOut")]
struct RealtimeMetricsOut<'a> {
    #[serde(rename = "errors", skip_serializing_if = "Vec::is_empty")]
    errors: &'a Vec<String>,
    hosts: &'a Vec<String>,
    #[serde(rename = "by_disk", skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted_ref")]
    by_disk: &'a HashMap<String, admin_types::DiskMetric>,
    #[serde(rename = "final")]
    final_: bool,
    aggregated: &'a RealtimeMetricGroups,
    #[serde(rename = "by_host", skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted_ref")]
    by_host: &'a HashMap<String, RealtimeMetricGroups>,
}

// encoding/json writes map keys sorted.
type SerResult<S> = std::result::Result<<S as serde::Serializer>::Ok, <S as serde::Serializer>::Error>;

fn sorted_ref<S: serde::Serializer, V: Serialize>(map: &&HashMap<String, V>, serializer: S) -> SerResult<S> {
    serializer.collect_map(map.iter().collect::<std::collections::BTreeMap<_, _>>())
}

fn sorted_jobs<S: serde::Serializer, V: Serialize>(map: &HashMap<String, V>, serializer: S) -> SerResult<S> {
    serializer.collect_map(map.iter().collect::<std::collections::BTreeMap<_, _>>())
}

// Go decodes `null` into a nil slice / map, so every member is optional here.
#[derive(Deserialize, Default)]
#[serde(rename = "realtimeMetricsIn")]
struct RealtimeMetricsIn {
    #[serde(default)]
    errors: Option<Vec<String>>,
    #[serde(default)]
    hosts: Option<Vec<String>>,
    #[serde(default)]
    by_disk: Option<HashMap<String, admin_types::DiskMetric>>,
    #[serde(default, rename = "final")]
    final_: Option<bool>,
    #[serde(default)]
    aggregated: Option<RealtimeMetricGroups>,
    #[serde(default)]
    by_host: Option<HashMap<String, RealtimeMetricGroups>>,
}

impl Serialize for RealtimeMetrics {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        RealtimeMetricsOut {
            errors: &self.realtime_metrics.errors,
            hosts: &self.realtime_metrics.hosts,
            by_disk: &self.realtime_metrics.by_disk,
            final_: self.realtime_metrics.final_,
            aggregated: &self.aggregated,
            by_host: &self.by_host,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for RealtimeMetrics {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let w = RealtimeMetricsIn::deserialize(deserializer)?;
        Ok(RealtimeMetrics {
            realtime_metrics: admin_types::RealtimeMetrics {
                errors: w.errors.unwrap_or_default(),
                hosts: w.hosts.unwrap_or_default(),
                by_disk: w.by_disk.unwrap_or_default(),
                final_: w.final_.unwrap_or_default(),
                ..Default::default()
            },
            aggregated: w.aggregated.unwrap_or_default(),
            by_host: w.by_host.unwrap_or_default(),
        })
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename = "realtimeMetricGroups")]
pub struct RealtimeMetricGroups {
    #[serde(flatten)]
    pub(crate) metrics: admin_types::Metrics,
    #[serde(rename = "batchJobs", default, skip_serializing_if = "Option::is_none")]
    pub(crate) batch_jobs: Option<BatchJobMetricsReport>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename = "batchJobMetricsReport")]
pub(crate) struct BatchJobMetricsReport {
    #[serde(rename = "collected")]
    pub(crate) collected_at: Timestamp,
    #[serde(rename = "Jobs")]
    #[serde(serialize_with = "sorted_jobs")]
    pub(crate) jobs: HashMap<String, BatchJobStatusMetric>,
}

impl BatchJobMetricsReport {
    /// Takes over what `other` reports: the later collection time, and the newer status of each job.
    fn merge(&mut self, other: &BatchJobMetricsReport) {
        if other.collected_at.is_after(self.collected_at) {
            self.collected_at = other.collected_at;
        }
        for (id, job) in other.jobs.iter() {
            let replace = self.jobs.get(id).is_none_or(|current| job.job_metric.last_update >= current.job_metric.last_update);
            if replace {
                self.jobs.insert(id.clone(), job.clone());
            }
        }
    }
}

impl RealtimeMetrics {
    pub fn merge(&mut self, other: Option<&RealtimeMetrics>) {
        let Some(other) = other else { return };
        self.realtime_metrics.merge(&other.realtime_metrics);
        self.aggregated.metrics.merge(&other.aggregated.metrics);
        if let Some(other_jobs) = &other.aggregated.batch_jobs {
            self.aggregated.batch_jobs.get_or_insert_with(|| BatchJobMetricsReport { jobs: HashMap::new(), ..Default::default() }).merge(other_jobs);
        }
        // maps.Copy(metrics.ByHost, other.ByHost)
        self.by_host.extend(other.by_host.iter().map(|(host, host_metrics)| (host.clone(), host_metrics.clone())));
    }
}

impl RealtimeMetricGroups {
    pub(crate) fn legacy(&self) -> admin_types::Metrics {
        let mut legacy = self.metrics.clone();
        if let Some(batch_jobs) = &self.batch_jobs {
            legacy.batch_jobs = Some(admin_types::BatchJobMetrics {
                collected_at: batch_jobs.collected_at,
                jobs: batch_jobs.jobs.iter().map(|(id, job)| (id.clone(), job.job_metric.clone())).collect(),
                ..Default::default()
            });
        }
        legacy
    }
}

impl RealtimeMetrics {
    pub fn legacy(&self) -> admin_types::RealtimeMetrics {
        let mut legacy = self.realtime_metrics.clone();
        legacy.aggregated = self.aggregated.legacy();
        // Go: if metrics.ByHost != nil
        if !self.by_host.is_empty() {
            legacy.by_host = self.by_host.iter().map(|(host, groups)| (host.clone(), groups.legacy())).collect();
        }
        legacy
    }
}

#[cfg(test)]
mod tests;
