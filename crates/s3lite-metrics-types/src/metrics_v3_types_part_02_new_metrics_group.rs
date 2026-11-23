//! Items lowered out of `cmd/metrics_v3_types/part_02_new_metrics_group` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::sync::Arc;
use crate::cmd::CollectorPath;
use std::collections::HashMap;
use crate::cmd::Loader;
use crate::cmd::MetricDescriptor;
use crate::cmd::MetricName;
use crate::cmd::MetricsCache;
use crate::cmd::MetricsGroup;
use anyhow::Result;
use crate::cmd::new_metric_values;
use crate::internal::logger;
use s3lite_promkit as prom;

impl MetricsGroup {
    /// A group of the given descriptors, which the loader must not exceed; there is at least one.
    pub fn new(path: CollectorPath, descriptors: Vec<MetricDescriptor>, loader: Loader) -> MetricsGroup {
        assert!(!descriptors.is_empty(), "Descriptors must be set");
        let descriptor_map = descriptors.iter().map(|descriptor| (descriptor.name.clone(), descriptor.clone())).collect();
        MetricsGroup {
            collector_path: path,
            descriptors,
            extra_labels: HashMap::new(),
            loader,
            cache: None,
            descriptor_map,
            buckets_lock: parking_lot::Mutex::new(()),
            buckets: parking_lot::RwLock::new(Vec::new()),
            descs: std::sync::OnceLock::new(),
        }
    }

    /// AddExtraLabels - adds extra (constant) label KV pairs to the metrics group.
    /// This is a helper to initialize the `ExtraLabels` field. The argument is a
    /// list of ordered label name and value pairs.
    pub fn add_extra_labels(&mut self, labels: &[&str]) {
        if !labels.len().is_multiple_of(2) {
            panic!("Labels must be an ordered list of name value pairs");
        }
        let mut i = 0;
        while i < labels.len() {
            self.extra_labels.insert(labels[i].to_string(), labels[i + 1].to_string());
            i += 2;
        }
    }

    /// IsBucketMetricsGroup - returns true if the given MetricsGroup is a bucket
    /// metrics group.
    pub fn is_bucket_metrics_group(&self) -> bool {
        matches!(self.loader, Loader::Bucket(_))
    }

    /// Describe - the descriptors of all metrics of the group.
    pub fn describe(&self) -> Vec<prom::Desc> {
        let prefix = self.collector_path.metric_prefix();
        self.descriptors.iter().map(|descriptor| descriptor.to_prom_desc(&prefix, &self.extra_labels)).collect()
    }

    /// Collect - loads the metrics of the group.
    pub fn collect_samples(&self) -> Vec<prom::Sample> {
        let mut metric_values = new_metric_values(self.descriptor_map.clone());

        let cache = self.cache.as_ref().expect("metrics cache not set");
        let error: Result<()> = match &self.loader {
            Loader::Bucket(load) => load(&GLOBAL_CONTEXT, &mut metric_values, cache, &self.buckets.read()),
            Loader::Plain(load) => load(&GLOBAL_CONTEXT, &mut metric_values, cache),
        };

        // There is no way to handle errors here, so we panic the current goroutine
        // and the Metrics API handler returns a 500 HTTP status code. This should
        // normally not happen, and usually indicates a bug.
        let werr = error.err().map(|error| error.context("failed to get metrics"));
        logger::critical_if(&GLOBAL_CONTEXT, werr.as_ref(), &[]);

        metric_values.to_prom_metrics(&self.collector_path.metric_prefix(), &self.extra_labels)
    }

    /// LockAndSetBuckets - locks the buckets and sets the given buckets. It returns
    /// a function to unlock the buckets.
    pub fn lock_and_set_buckets(&self, buckets: Vec<String>) -> Box<dyn FnOnce()> {
        // TODO(port): Go holds bucketsLock until the returned unlock fn is called;
        // the guard is leaked here and released in the returned closure via force_unlock.
        std::mem::forget(self.buckets_lock.lock());
        *self.buckets.write() = buckets;
        let lock: *const parking_lot::Mutex<()> = &self.buckets_lock;
        let lock = SendMutexPointer(lock);
        Box::new(move || {
            let lock = lock;
            unsafe { (*lock.0).force_unlock(parking_lot::lock_api::GuardSend::new()) }
        })
    }

    /// MetricFQN - returns the fully qualified name for the given metric name.
    pub fn metric_fqn(&self, name: impl Into<MetricName>) -> String {
        let name: MetricName = name.into();
        let Some(descriptor) = self.descriptor_map.get(&name) else { return String::new() };
        descriptor.to_prom_name(&self.collector_path.metric_prefix())
    }

    /// SetCache is a helper to initialize MetricsGroup. It sets the cache object.
    pub fn set_cache(&mut self, cache: Arc<MetricsCache>) {
        self.cache = Some(cache);
    }
}

pub struct SendMutexPointer(pub *const parking_lot::Mutex<()>);

unsafe impl Send for SendMutexPointer {}

impl prom::Collector for MetricsGroup {
    fn desc(&self) -> Vec<&prom::Desc> {
        self.descs.get_or_init(|| self.describe()).iter().collect()
    }

    fn collect(&self) -> Vec<prom::MetricFamily> {
        prom::families(self.collect_samples())
    }
}
