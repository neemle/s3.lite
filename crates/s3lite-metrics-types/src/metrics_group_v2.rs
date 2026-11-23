//! The cached metric group and the clone of a metric value.
#![warn(unused_must_use)]
use crate::metrics_v2_part_01_node_collector::{MetricV2, MetricsGroupOpts, MetricsGroupV2};
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::cachevalue;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

/// What a metric group needs to know about the process before it reports: whether the services it depends on are up. The
/// process state implements it; a group whose dependencies are not up reports nothing. (A DIP seam between the metric
/// vocabulary below the process state and the state itself; a test double answers without a process.)
pub trait MetricsDependencies: Send + Sync {
    fn dependencies_are_up(&self, opts: &MetricsGroupOpts) -> bool;
}

impl MetricsGroupV2 {
    // RegisterRead register the metrics populator function to be used
    // to populate new values upon cache invalidation.
    pub fn register_read<F, Fut>(&mut self, dependencies: &'static dyn MetricsDependencies, read: F)
    where
        F: Fn(Ctx) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Vec<MetricV2>> + Send + 'static,
    {
        let read = Arc::new(read);
        let metrics_group_opts = self.metrics_group_opts;
        self.metrics_cache = Some(cachevalue::new_from_func(self.cache_interval,
            cachevalue::Opts { return_last_good: true, ..Default::default() },
            Arc::new(move || -> Result<Vec<MetricV2>> {
                if !dependencies.dependencies_are_up(&metrics_group_opts) {
                    return Ok(vec![]);
                }
                Ok(s3lite_rt::block_on(read(GLOBAL_CONTEXT.clone())))
            }),
        ));
    }

    // Get - returns cached value always upton the configured TTL,
    // once the TTL expires "read()" registered function is called
    // to return the new values and updated.
    pub async fn get_value(&self) -> Vec<MetricV2> {
        let cached = self.metrics_cache.as_ref().unwrap().get_value().unwrap_or_default();
        cached.iter().map(MetricV2::clone_).collect() // Go: m[i].clone()
    }
}

impl MetricV2 {
    pub fn clone_(&self) -> MetricV2 {
        let mut metric = MetricV2 {
            description: self.description.clone(),
            value: self.value,
            histogram_bucket_label: self.histogram_bucket_label.clone(),
            static_labels: HashMap::with_capacity(self.static_labels.len()),
            variable_labels: HashMap::with_capacity(self.variable_labels.len()),
            histogram: HashMap::with_capacity(self.histogram.len()),
        };
        metric.static_labels.extend(self.static_labels.iter().map(|(k, value)| (k.clone(), value.clone())));
        metric.variable_labels.extend(self.variable_labels.iter().map(|(k, value)| (k.clone(), value.clone())));
        metric.histogram.extend(self.histogram.iter().map(|(k, value)| (k.clone(), *value)));
        metric
    }
}
