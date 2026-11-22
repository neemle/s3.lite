//! Items lowered out of `cmd/metrics_v2/part_01_node_collector` so that the crates form a DAG (services split, phase A).

use std::sync::Arc;
use serde::Deserialize;
use std::time::Duration;
use std::collections::HashMap;
use serde::Serialize;
use std::borrow::Cow;
use s3lite_kernel::domain::kernel::cachevalue;

// v2MetricsMaxBuckets enforces a bucket count limit on metrics for v2 calls.
// If people hit this limit, they should move to v3, as certain calls explode with high bucket count.
pub(crate) const V2_METRICS_MAX_BUCKETS: usize = 100;

// MetricNamespace is top level grouping of metrics to create the metric name.
pub type MetricNamespace = Cow<'static, str>;

// MetricSubsystem is the sub grouping for metrics within a namespace.
pub type MetricSubsystem = Cow<'static, str>;

pub(crate) const NODE_METRIC_NAMESPACE: MetricNamespace = Cow::Borrowed("minio_node");

pub(crate) const DRIVE_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("drive");

pub(crate) const INTERFACE_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("if");

pub(crate) const MEM_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("mem");

pub const CPU_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("cpu_avg");

pub(crate) const REPLICATION_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("replication");

pub(crate) const TIER_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("tier");

// MetricName are the individual names for the metric.
pub type MetricName = Cow<'static, str>;

pub(crate) const TTLB_DISTRIBUTION: MetricName = Cow::Borrowed("ttlb_seconds_distribution");

pub(crate) const TIER_REQUESTS_SUCCESS: MetricName = Cow::Borrowed("requests_success");

pub(crate) const TIER_REQUESTS_FAILURE: MetricName = Cow::Borrowed("requests_failure");

// MetricTypeV2 for the types of metrics supported
pub type MetricTypeV2 = Cow<'static, str>;

pub const GAUGE_METRIC: MetricTypeV2 = Cow::Borrowed("gaugeMetric");

pub const COUNTER_METRIC: MetricTypeV2 = Cow::Borrowed("counterMetric");

// MetricDescription describes the metric
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MetricDescription {
    #[serde(rename = "MetricNamespace")]
    pub namespace: MetricNamespace,
    #[serde(rename = "Subsystem")]
    pub subsystem: MetricSubsystem,
    #[serde(rename = "MetricName")]
    pub name: MetricName,
    #[serde(rename = "Help")]
    pub help: String,
    #[serde(rename = "Type")]
    pub type_: MetricTypeV2,
}

// MetricV2 captures the details for a metric
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MetricV2 {
    #[serde(rename = "Description")]
    pub description: MetricDescription,
    #[serde(rename = "StaticLabels")]
    pub static_labels: HashMap<String, String>,
    #[serde(rename = "Value")]
    pub value: f64,
    #[serde(rename = "VariableLabels")]
    pub variable_labels: HashMap<String, String>,
    #[serde(rename = "HistogramBucketLabel")]
    pub histogram_bucket_label: String,
    #[serde(rename = "Histogram")]
    pub histogram: HashMap<String, u64>,
}

impl MetricDescription {
    /// The description of the metric `name` of `subsystem` in `namespace`.
    pub fn new(namespace: MetricNamespace, subsystem: MetricSubsystem, name: MetricName, help: impl Into<String>, type_: MetricTypeV2) -> MetricDescription {
        MetricDescription { namespace, subsystem, name, help: help.into(), type_ }
    }
}

impl MetricV2 {
    /// A metric of `description` with `value`.
    pub fn of(description: MetricDescription, value: f64) -> MetricV2 {
        MetricV2 { description, value, ..Default::default() }
    }

    /// The metric with the variable labels `labels` (name, value).
    pub(crate) fn labelled<const N: usize>(mut self, labels: [(&str, String); N]) -> MetricV2 {
        self.variable_labels = labels.into_iter().map(|(name, value)| (name.to_string(), value)).collect();
        self
    }

    /// A histogram metric: its buckets, named by the label `bucket_label`.
    pub(crate) fn histogram(description: MetricDescription, bucket_label: &str, histogram: HashMap<String, u64>) -> MetricV2 {
        MetricV2 { description, histogram_bucket_label: bucket_label.to_string(), histogram, ..Default::default() }
    }
}

// MetricsGroupV2 are a group of metrics that are initialized together.
#[derive(Default)]
pub struct MetricsGroupV2 {
    pub metrics_cache: Option<Arc<cachevalue::Cache<Vec<MetricV2>>>>, // msg:"-"
    pub cache_interval: Duration,
    pub metrics_group_opts: MetricsGroupOpts,
}

// MetricsGroupOpts are a group of metrics opts to be used to initialize the metrics group.
#[derive(Clone, Copy, Debug, Default)]
pub struct MetricsGroupOpts {
    pub depend_global_object_api: bool,
    pub depend_global_auth_n_plugin: bool,
    pub depend_global_site_replication_sys: bool,
    pub depend_global_notification_sys: bool,
    pub depend_global_kms: bool,
    pub bucket_only: bool,
    /// Kept for the msgp codec (the Go wire type has the field); nothing depends on a lambda target list any more.
    pub depend_global_lambda_target_list: bool,
    pub depend_global_iam_sys: bool,
    pub depend_global_lock_server: bool,
    pub depend_global_is_dist_erasure: bool,
    pub depend_global_background_heal_state: bool,
    pub depend_bucket_target_sys: bool,
}
