use std::sync::Arc;
use crate::cmd::{
    BucketMetricsLoaderFn, CollectorPath, Loader, MetricDescriptor, MetricName, MetricType,
    MetricValues, MetricsCache, MetricsGroup, MetricsLoaderFn,
};
use std::collections::HashMap;
use anyhow::Result;
use s3lite_ctx::Ctx;
use crate::metrics_v3_types::constants::RANGE_L;

pub fn metric_type_string(metric_type: MetricType) -> String {
    match metric_type {
        MetricType::Counter => "counter".to_string(),
        MetricType::Gauge => "gauge".to_string(),
    }
}

/// NewCounterMD - creates a new counter metric descriptor.
pub fn new_counter_md(name: impl Into<MetricName>, help: &str, labels: &[&str]) -> MetricDescriptor {
    MetricDescriptor {
        name: name.into(),
        type_: MetricType::Counter,
        help: help.to_string(),
        variable_labels: labels.iter().map(std::string::ToString::to_string).collect(),
        label_set: None,
    }
}

/// NewGaugeMD - creates a new gauge metric descriptor.
pub fn new_gauge_md(name: impl Into<MetricName>, help: &str, labels: &[&str]) -> MetricDescriptor {
    MetricDescriptor {
        name: name.into(),
        type_: MetricType::Gauge,
        help: help.to_string(),
        variable_labels: labels.iter().map(std::string::ToString::to_string).collect(),
        label_set: None,
    }
}

/// SetHistogramValues - sets values for the given MetricName using the provided map of
/// range to value.
pub fn set_histogram_values<V: Copy + Into<f64>>(metrics: &mut MetricValues, name: impl Into<MetricName>, values: &HashMap<String, V>, labels: &[&str]) {
    let name: MetricName = name.into();
    for (rng, value) in values {
        let mut all_labels: Vec<&str> = labels.to_vec();
        all_labels.push(RANGE_L);
        all_labels.push(rng.as_str());
        metrics.set(name.clone(), (*value).into(), &all_labels);
    }
}

/// JoinLoaders - joins multiple loaders into a single loader. The returned
/// loader will call each of the given loaders in order. If any of the loaders
/// return an error, the returned loader will return that error.
pub fn join_loaders(loaders: Vec<MetricsLoaderFn>) -> MetricsLoaderFn {
    Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache| -> Result<()> {
        for loader in &loaders {
            loader(ctx, metrics, cache)?;
        }
        Ok(())
    })
}

/// JoinBucketLoaders - joins multiple bucket loaders into a single loader,
/// similar to `JoinLoaders`.
pub fn join_bucket_loaders(loaders: Vec<BucketMetricsLoaderFn>) -> BucketMetricsLoaderFn {
    Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache, buckets: &[String]| -> Result<()> {
        for loader in &loaders {
            loader(ctx, metrics, cache, buckets)?;
        }
        Ok(())
    })
}

/// NewMetricsGroup creates a new MetricsGroup. To create a metrics group for
/// metrics with a `bucket` dimension (label), use `NewBucketMetricsGroup`.
///
/// The `loader` function loads metrics from the cache and the system.
pub fn new_metrics_group(path: CollectorPath, descriptors: Vec<MetricDescriptor>, loader: MetricsLoaderFn) -> MetricsGroup {
    MetricsGroup::new(path, descriptors, Loader::Plain(loader))
}

/// NewBucketMetricsGroup creates a new MetricsGroup for metrics with a `bucket`
/// dimension (label).
///
/// The `loader` function loads metrics from the cache and the system for a given
/// list of buckets.
pub fn new_bucket_metrics_group(path: CollectorPath, descriptors: Vec<MetricDescriptor>, loader: BucketMetricsLoaderFn) -> MetricsGroup {
    MetricsGroup::new(path, descriptors, Loader::Bucket(loader))
}
