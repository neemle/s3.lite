//! Items lowered out of `cmd/metrics_v2/part_01_node_collector` so that the crates form a DAG (services split, phase A).

use serde::Deserialize;
use std::collections::HashMap;
use s3lite_service_core::cmd::MetricName;
use s3lite_service_core::cmd::MetricSubsystem;
use serde::Serialize;
use std::borrow::Cow;

// MetricNamespace is top level grouping of metrics to create the metric name.
pub type MetricNamespace = Cow<'static, str>;

// MetricTypeV2 for the types of metrics supported
pub type MetricTypeV2 = Cow<'static, str>;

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
    pub fn labelled<const N: usize>(mut self, labels: [(&str, String); N]) -> MetricV2 {
        self.variable_labels = labels.into_iter().map(|(name, value)| (name.to_string(), value)).collect();
        self
    }

    /// A histogram metric: its buckets, named by the label `bucket_label`.
    pub fn histogram(description: MetricDescription, bucket_label: &str, histogram: HashMap<String, u64>) -> MetricV2 {
        MetricV2 { description, histogram_bucket_label: bucket_label.to_string(), histogram, ..Default::default() }
    }
}
