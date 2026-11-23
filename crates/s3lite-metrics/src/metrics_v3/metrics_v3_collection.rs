use s3lite_promkit as prom;
use std::sync::Arc;
use s3lite_service_core::cmd::{
    CollectorPath, MetricsGroup,
};
use std::collections::HashMap;

pub struct MetricsV3Collection {
    pub mg_map: HashMap<CollectorPath, Arc<MetricsGroup>>,
    pub bucket_mg_map: HashMap<CollectorPath, Arc<MetricsGroup>>,

    // Gatherers for non-bucket MetricsGroup's
    pub mg_gatherers: HashMap<CollectorPath, Arc<prom::Registry>>,

    pub collector_paths: Vec<CollectorPath>,
}
