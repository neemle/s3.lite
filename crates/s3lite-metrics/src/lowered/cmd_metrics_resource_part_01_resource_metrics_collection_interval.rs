//! Items lowered out of `cmd/metrics_resource/part_01_resource_metrics_collection_interval` so that the crates form a DAG (services split, phase A).



use crate::cmd::AppState;
use std::sync::Arc;
use std::time::Duration;
use crate::cmd::MetricsGroupV2;
pub const RESOURCE_METRICS_CACHE_INTERVAL: Duration = Duration::from_secs(60);

// srvResourceCollector is the Collector for resource metrics
pub struct SrvResourceCollector {
    pub app: &'static AppState,
    pub metrics_groups: Vec<Arc<MetricsGroupV2>>,
}
