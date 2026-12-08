//! PORT OF go-src/cmd/metrics.go (573 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod http_requests_duration_tests;
#[cfg(test)]
mod storage_metrics_prometheus_tests;

mod constants;
mod metrics_prometheus;
#[cfg(test)]
pub(crate) use metrics_prometheus::SRV_COLLECTOR_NAME;

pub use constants::{
    BUCKET_NAMESPACE, DISK_NAMESPACE, HEAL_METRICS_NAMESPACE, INTER_NODE_NAMESPACE,
    METRICS_CONTENT_TYPE, S3_NAMESPACE, SRV_NAMESPACE, SRV_VERSION_INFO,
};
pub use metrics_prometheus::{
    bucket_usage_metrics_prometheus, healing_metrics_prometheus, http_metrics_prometheus,
    init_metrics, metrics_authorize, metrics_legacy_scrape, network_metrics_prometheus,
    new_srv_collector, node_health_metrics_prometheus, srv_samples, storage_metrics_prometheus,
};
