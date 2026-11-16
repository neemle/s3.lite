//! PORT OF go-src/cmd/metrics-batch.go (78 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use crate::madmin;

// Go embeds madmin.RealtimeMetrics; the outer `aggregated` / `by_host` shadow the embedded ones (encoding/json keeps
// only the outermost field of a name), so the wire object is errors, hosts, by_disk, final (embedded, field order of
// the struct), then the outer aggregated and by_host. serde `flatten` would write `aggregated` twice and refuse to
// read it back.
#[derive(Clone, Default)]
pub struct realtimeMetrics {
    pub RealtimeMetrics: madmin::RealtimeMetrics,
    pub Aggregated: realtimeMetricGroups,
    pub ByHost: HashMap<String, realtimeMetricGroups>,
}

#[derive(Serialize)]
struct realtimeMetricsOut<'a> {
    #[serde(rename = "errors", skip_serializing_if = "Vec::is_empty")]
    errors: &'a Vec<String>,
    hosts: &'a Vec<String>,
    #[serde(rename = "by_disk", skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted_ref")]
    by_disk: &'a HashMap<String, madmin::DiskMetric>,
    #[serde(rename = "final")]
    final_: bool,
    aggregated: &'a realtimeMetricGroups,
    #[serde(rename = "by_host", skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted_ref")]
    by_host: &'a HashMap<String, realtimeMetricGroups>,
}

// encoding/json writes map keys sorted.
type SerResult<S> = std::result::Result<<S as serde::Serializer>::Ok, <S as serde::Serializer>::Error>;

fn sorted_ref<S: serde::Serializer, V: Serialize>(m: &&HashMap<String, V>, s: S) -> SerResult<S> {
    s.collect_map(m.iter().collect::<std::collections::BTreeMap<_, _>>())
}

fn sorted_jobs<S: serde::Serializer, V: Serialize>(m: &HashMap<String, V>, s: S) -> SerResult<S> {
    s.collect_map(m.iter().collect::<std::collections::BTreeMap<_, _>>())
}

// Go decodes `null` into a nil slice / map, so every member is optional here.
#[derive(Deserialize, Default)]
struct realtimeMetricsIn {
    #[serde(default)]
    errors: Option<Vec<String>>,
    #[serde(default)]
    hosts: Option<Vec<String>>,
    #[serde(default)]
    by_disk: Option<HashMap<String, madmin::DiskMetric>>,
    #[serde(default, rename = "final")]
    final_: Option<bool>,
    #[serde(default)]
    aggregated: Option<realtimeMetricGroups>,
    #[serde(default)]
    by_host: Option<HashMap<String, realtimeMetricGroups>>,
}

impl Serialize for realtimeMetrics {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        realtimeMetricsOut {
            errors: &self.RealtimeMetrics.Errors,
            hosts: &self.RealtimeMetrics.Hosts,
            by_disk: &self.RealtimeMetrics.ByDisk,
            final_: self.RealtimeMetrics.Final,
            aggregated: &self.Aggregated,
            by_host: &self.ByHost,
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for realtimeMetrics {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let w = realtimeMetricsIn::deserialize(d)?;
        Ok(realtimeMetrics {
            RealtimeMetrics: madmin::RealtimeMetrics {
                Errors: w.errors.unwrap_or_default(),
                Hosts: w.hosts.unwrap_or_default(),
                ByDisk: w.by_disk.unwrap_or_default(),
                Final: w.final_.unwrap_or_default(),
                ..Default::default()
            },
            Aggregated: w.aggregated.unwrap_or_default(),
            ByHost: w.by_host.unwrap_or_default(),
        })
    }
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
    pub CollectedAt: Timestamp,
    #[serde(serialize_with = "sorted_jobs")]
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
            if otherJobs.CollectedAt.is_after(jobs.CollectedAt) {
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
