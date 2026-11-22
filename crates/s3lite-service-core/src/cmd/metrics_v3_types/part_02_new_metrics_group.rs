use super::super::*;
use crate::prelude::*;
use super::*;
use crate::cmd::BucketMetricsLoaderFn;
use crate::cmd::CollectorPath;
use crate::cmd::Loader;
use crate::cmd::MetricDescriptor;
use crate::cmd::MetricsGroup;
use crate::cmd::MetricsLoaderFn;
use crate::cmd::lowered::SendPtr;
use crate::internal::logger;
use s3lite_promkit as prom;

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


unsafe impl Send for SendPtr {}


#[cfg(test)]
pub mod tests;
