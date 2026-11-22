use std::sync::Arc;
use s3lite_service_core::cmd::CollectorPath;
use std::collections::HashMap;
use s3lite_service_core::cmd::MetricsGroup;
use s3lite_promkit as prom;

// Collector paths.
//
// These are paths under the top-level /minio/metrics/v3 metrics endpoint. Each
// of these paths returns a set of V3 metrics.
//
// Per-bucket metrics endpoints always start with /bucket and the bucket name is
// appended to the path. e.g. if the collector path is /bucket/api, the endpoint
// for the bucket "mybucket" would be /minio/metrics/v3/bucket/api/mybucket
pub(crate) const API_REQUESTS_COLLECTOR_PATH: CollectorPath = CollectorPath("/api/requests");

pub(crate) const BUCKET_API_COLLECTOR_PATH: CollectorPath = CollectorPath("/bucket/api");
pub(crate) const BUCKET_REPLICATION_COLLECTOR_PATH: CollectorPath = CollectorPath("/bucket/replication");

pub(crate) const SYSTEM_NETWORK_INTERNODE_COLLECTOR_PATH: CollectorPath = CollectorPath("/system/network/internode");
pub(crate) const SYSTEM_DRIVE_COLLECTOR_PATH: CollectorPath = CollectorPath("/system/drive");
pub(crate) const SYSTEM_MEMORY_COLLECTOR_PATH: CollectorPath = CollectorPath("/system/memory");
pub(crate) const SYSTEM_CPU_COLLECTOR_PATH: CollectorPath = CollectorPath("/system/cpu");
pub(crate) const SYSTEM_PROCESS_COLLECTOR_PATH: CollectorPath = CollectorPath("/system/process");

pub(crate) const CLUSTER_HEALTH_COLLECTOR_PATH: CollectorPath = CollectorPath("/cluster/health");
pub(crate) const CLUSTER_USAGE_OBJECTS_COLLECTOR_PATH: CollectorPath = CollectorPath("/cluster/usage/objects");
pub(crate) const CLUSTER_USAGE_BUCKETS_COLLECTOR_PATH: CollectorPath = CollectorPath("/cluster/usage/buckets");
pub(crate) const CLUSTER_ERASURE_SET_COLLECTOR_PATH: CollectorPath = CollectorPath("/cluster/erasure-set");
pub(crate) const CLUSTER_IAM_COLLECTOR_PATH: CollectorPath = CollectorPath("/cluster/iam");
pub(crate) const CLUSTER_CONFIG_COLLECTOR_PATH: CollectorPath = CollectorPath("/cluster/config");

pub(crate) const ILM_COLLECTOR_PATH: CollectorPath = CollectorPath("/ilm");
pub(crate) const AUDIT_COLLECTOR_PATH: CollectorPath = CollectorPath("/audit");
pub(crate) const LOGGER_WEBHOOK_COLLECTOR_PATH: CollectorPath = CollectorPath("/logger/webhook");
pub(crate) const REPLICATION_COLLECTOR_PATH: CollectorPath = CollectorPath("/replication");
pub(crate) const NOTIFICATION_COLLECTOR_PATH: CollectorPath = CollectorPath("/notification");
pub(crate) const SCANNER_COLLECTOR_PATH: CollectorPath = CollectorPath("/scanner");

pub(crate) const CLUSTER_BASE_PATH: &str = "/cluster";

pub struct MetricsV3Collection {
    pub mg_map: HashMap<CollectorPath, Arc<MetricsGroup>>,
    pub bucket_mg_map: HashMap<CollectorPath, Arc<MetricsGroup>>,

    // Gatherers for non-bucket MetricsGroup's
    pub mg_gatherers: HashMap<CollectorPath, Arc<prom::Registry>>,

    pub collector_paths: Vec<CollectorPath>,
}
