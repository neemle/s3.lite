//! Items lowered out of `cmd/metrics_v2/part_01_node_collector` so that the crates form a DAG (services split, phase A).

use s3lite_service_core::cmd::MetricName;
use s3lite_api_vocabulary::MetricNamespace;
use s3lite_service_core::cmd::MetricSubsystem;
use s3lite_api_vocabulary::MetricTypeV2;
use std::borrow::Cow;

// v2MetricsMaxBuckets enforces a bucket count limit on metrics for v2 calls.
// If people hit this limit, they should move to v3, as certain calls explode with high bucket count.
pub const V2_METRICS_MAX_BUCKETS: usize = 100;

pub const NODE_METRIC_NAMESPACE: MetricNamespace = Cow::Borrowed("minio_node");

pub const TIER_SUBSYSTEM: MetricSubsystem = Cow::Borrowed("tier");

pub const TTLB_DISTRIBUTION: MetricName = Cow::Borrowed("ttlb_seconds_distribution");

pub const TIER_REQUESTS_SUCCESS: MetricName = Cow::Borrowed("requests_success");

pub const TIER_REQUESTS_FAILURE: MetricName = Cow::Borrowed("requests_failure");

pub const GAUGE_METRIC: MetricTypeV2 = Cow::Borrowed("gaugeMetric");

pub const COUNTER_METRIC: MetricTypeV2 = Cow::Borrowed("counterMetric");
