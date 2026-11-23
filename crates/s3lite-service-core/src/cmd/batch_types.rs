//! Vocabulary of the batch context that the core and the crates below it share.
#![warn(unused_must_use)]
use super::*;

use parking_lot::Mutex as PMutex;

use s3lite_time::Timestamp;
use crate::prelude::*;
use crate::admin_types;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ctx::Ctx;
use crate::s3_client as s3c;
use s3lite_rt::supervisor::spawn_supervised;
use std::collections::HashMap;
use hmac::{Hmac, Mac};
use std::sync::LazyLock;
use sha2::Sha256;
use subtle::ConstantTimeEq;
use crate::internal::auth;
use crate::pkg::policy;

// BatchError - batch job lookup and manifest failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum BatchError {
    #[error("invalid batch job manifest")]
    InvalidBatchJobManifest,
    /// Go `errors.New(..)` sentinels: SentinelErr matches by message through errors::Is, also after the error was re-wrapped
    /// from a borrowed copy (a plain unit struct would only match while it is still the original typed value).
    #[error("no such job")]
    NoSuchJob,
}

//msgp:ignore batchReplicationJobError
#[derive(Debug, Clone, Default)]
pub struct BatchReplicationJobError {
    pub code: String,
    pub description: String,
    pub http_status_code: i64,
}

impl BatchReplicationJobError {
    fn new(code: &str, description: String, status: ::http::StatusCode) -> Self {
        BatchReplicationJobError { code: code.to_string(), description, http_status_code: i64::from(status.as_u16()) }
    }

    pub fn error(&self) -> String {
        self.description.clone()
    }
}

impl std::fmt::Display for BatchReplicationJobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for BatchReplicationJobError {}

// batchJobPrincipal is a submitter resolved against current IAM state.
#[derive(Clone, Default)]
pub struct BatchJobPrincipal {
    pub ctx: Option<Ctx>,
    // What the evaluation reads (IAM, configuration); set by the submitter that resolves the principal.
    pub auth: Option<AuthCtx<'static>>,
    pub typ: String,
    pub access_key: String,
    pub parent_user: String,
    pub groups: Vec<String>,
    pub claims: HashMap<String, serde_json::Value>,
    pub owner: bool,
    pub temp: bool,    // evaluated as a temporary credential
    pub service: bool, // evaluated as a service account
}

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

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename = "realtimeMetricGroups")]
pub struct RealtimeMetricGroups {
    #[serde(flatten)]
    pub metrics: admin_types::Metrics,
    #[serde(rename = "batchJobs", default, skip_serializing_if = "Option::is_none")]
    pub batch_jobs: Option<BatchJobMetricsReport>,
}

impl RealtimeMetricGroups {
    pub fn legacy(&self) -> admin_types::Metrics {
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

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename = "batchJobMetricsReport")]
pub struct BatchJobMetricsReport {
    #[serde(rename = "collected")]
    pub collected_at: Timestamp,
    #[serde(rename = "Jobs")]
    #[serde(serialize_with = "sorted_jobs")]
    pub jobs: HashMap<String, BatchJobStatusMetric>,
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

/// What the metrics collectors of the core read of the batch job metrics (the batch crate implements it over its job records).
pub trait BatchMetricsView: HubAny + Send + Sync {
    /// The figures of one job (all jobs when `job_id` is empty).
    fn report(&self, job_id: &str) -> BatchJobMetricsReport;
}

fn sorted_ref<S: serde::Serializer, V: Serialize>(map: &&HashMap<String, V>, serializer: S) -> SerResult<S> {
    serializer.collect_map(map.iter().collect::<std::collections::BTreeMap<_, _>>())
}

fn sorted_jobs<S: serde::Serializer, V: Serialize>(map: &HashMap<String, V>, serializer: S) -> SerResult<S> {
    serializer.collect_map(map.iter().collect::<std::collections::BTreeMap<_, _>>())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "batchJobStatusMetric")]
pub struct BatchJobStatusMetric {
    #[serde(flatten)]
    pub job_metric: admin_types::JobMetric,
    #[serde(rename = "versionsSkippedLocked", skip_serializing_if = "Option::is_none", default)]
    pub versions_skipped_locked: Option<i64>,
    #[serde(rename = "keysRefused", skip_serializing_if = "is_zero_i64", default)]
    pub keys_refused: i64,
    #[serde(rename = "failureReason", skip_serializing_if = "String::is_empty", default)]
    pub failure_reason: String,
    #[serde(rename = "pausedReason", skip_serializing_if = "String::is_empty", default)]
    pub paused_reason: String,
}

// encoding/json writes map keys sorted.
type SerResult<S> = std::result::Result<<S as serde::Serializer>::Ok, <S as serde::Serializer>::Error>;

fn is_zero_i64(value: &i64) -> bool {
    *value == 0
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

