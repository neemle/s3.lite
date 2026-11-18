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
    pub aggregated: RealtimeMetricGroups,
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

fn sorted_ref<S: serde::Serializer, V: Serialize>(map: &&HashMap<String, V>, s: S) -> SerResult<S> {
    s.collect_map(map.iter().collect::<std::collections::BTreeMap<_, _>>())
}

fn sorted_jobs<S: serde::Serializer, V: Serialize>(map: &HashMap<String, V>, s: S) -> SerResult<S> {
    s.collect_map(map.iter().collect::<std::collections::BTreeMap<_, _>>())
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
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        RealtimeMetricsOut {
            errors: &self.realtime_metrics.errors,
            hosts: &self.realtime_metrics.hosts,
            by_disk: &self.realtime_metrics.by_disk,
            final_: self.realtime_metrics.final_,
            aggregated: &self.aggregated,
            by_host: &self.by_host,
        }
        .serialize(s)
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
    pub metrics: admin_types::Metrics,
    #[serde(rename = "batchJobs", default, skip_serializing_if = "Option::is_none")]
    pub(crate) batch_jobs: Option<BatchJobMetricsReport>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename = "batchJobMetricsReport")]
pub(crate) struct BatchJobMetricsReport {
    #[serde(rename = "collected")]
    pub collected_at: Timestamp,
    #[serde(rename = "Jobs")]
    #[serde(serialize_with = "sorted_jobs")]
    pub jobs: HashMap<String, BatchJobStatusMetric>,
}

impl RealtimeMetrics {
    pub fn merge(&mut self, other: Option<&RealtimeMetrics>) {
        let metrics = self;
        let Some(other) = other else { return };
        metrics.realtime_metrics.merge(&other.realtime_metrics);
        metrics.aggregated.metrics.merge(&other.aggregated.metrics);
        if other.aggregated.batch_jobs.is_some() {
            if metrics.aggregated.batch_jobs.is_none() {
                metrics.aggregated.batch_jobs = Some(BatchJobMetricsReport { jobs: HashMap::new(), ..Default::default() });
            }
            let jobs = metrics.aggregated.batch_jobs.as_mut().unwrap();
            let other_jobs = other.aggregated.batch_jobs.as_ref().unwrap();
            if other_jobs.collected_at.is_after(jobs.collected_at) {
                jobs.collected_at = other_jobs.collected_at;
            }
            for (id, job) in other_jobs.jobs.iter() {
                let replace = jobs.jobs.get(id).is_none_or(|current| job.job_metric.last_update >= current.job_metric.last_update);
                if replace {
                    jobs.jobs.insert(id.clone(), job.clone());
                }
            }
        }
        if !other.by_host.is_empty() {
            // maps.Copy(metrics.ByHost, other.ByHost)
            for (k, v) in other.by_host.iter() {
                metrics.by_host.insert(k.clone(), v.clone());
            }
        }
    }
}

impl RealtimeMetricGroups {
    pub fn legacy(&self) -> admin_types::Metrics {
        let metrics = self;
        let mut out = metrics.metrics.clone();
        if let Some(bj) = &metrics.batch_jobs {
            let mut b = admin_types::BatchJobMetrics {
                collected_at: bj.collected_at,
                jobs: HashMap::with_capacity(bj.jobs.len()),
                ..Default::default()
            };
            for (id, job) in bj.jobs.iter() {
                b.jobs.insert(id.clone(), job.job_metric.clone());
            }
            out.batch_jobs = Some(b);
        }
        out
    }
}

impl RealtimeMetrics {
    pub fn legacy(&self) -> admin_types::RealtimeMetrics {
        let metrics = self;
        let mut out = metrics.realtime_metrics.clone();
        out.aggregated = metrics.aggregated.legacy();
        // Go: if metrics.ByHost != nil
        if !metrics.by_host.is_empty() {
            out.by_host = HashMap::with_capacity(metrics.by_host.len());
            for (host, groups) in metrics.by_host.iter() {
                out.by_host.insert(host.clone(), groups.legacy());
            }
        }
        out
    }
}
