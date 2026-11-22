//! Items lowered out of `cmd/metrics_resource/part_01_resource_metrics_collection_interval` so that the crates form a DAG (services split, phase A).

use crate::cmd::AppState;
use std::sync::Arc;
use serde::Deserialize;
use std::time::Duration;
use std::collections::HashMap;
use crate::cmd::MetricName;
use crate::cmd::MetricsGroupV2;
use serde::Serialize;
use s3lite_ctx::Ctx;
use std::borrow::Cow;
use s3lite_admin_types;

pub const RESOURCE_METRICS_CACHE_INTERVAL: Duration = Duration::from_secs(60);

// ResourceMetrics is a map of unique key identifying
// a resource metric (e.g. reads_per_sec_{node}_{drive})
// to its data
pub type ResourceMetrics = HashMap<String, ResourceMetric>;

// ResourceMetric represents a single resource metric
// The metrics are collected from all servers periodically
// and stored in the resource metrics map.
// It also maintains the count of number of times this metric
// was collected since the server started, and the sum,
// average and max values across the same.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ResourceMetric {
    #[serde(rename = "Name")]
    pub name: MetricName,
    #[serde(rename = "Labels")]
    pub labels: HashMap<String, String>,

    // value captured in current cycle
    #[serde(rename = "Current")]
    pub current: f64,

    // Used when system provides cumulative (since uptime) values
    // helps in calculating the current value by comparing the new
    // cumulative value with previous one
    #[serde(rename = "Cumulative")]
    pub cumulative: f64,

    #[serde(rename = "Max")]
    pub max: f64,
    #[serde(rename = "Avg")]
    pub avg: f64,
    #[serde(rename = "Sum")]
    pub sum: f64,
    #[serde(rename = "Count")]
    pub count: u64,
}

// srvResourceCollector is the Collector for resource metrics
pub struct SrvResourceCollector {
    pub app: &'static AppState,
    pub metrics_groups: Vec<Arc<MetricsGroupV2>>,
}
