use std::sync::Arc;
use s3lite_types::reloc::api_shapes::Bucket;
use crate::MetricType::Counter;
use crate::MetricType::Gauge;
use std::collections::HashMap;
use std::collections::HashSet;
use s3lite_service_core::cmd::MetricDescription;
use s3lite_service_core::cmd::MetricName;
use crate::MetricsCache;
use crate::Loader::Plain;
use anyhow::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_service_core::cmd::get_histogram_metrics;
use s3lite_ctx::Ctx;
use s3lite_promkit as prom;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CollectorPath(pub &'static str);

impl CollectorPath {
    // metricPrefix converts a collector path to a metric name prefix. The path is
    // converted to snake-case (by replaced '/' and '-' with '_') and prefixed with
    // `srv_`.
    pub fn metric_prefix(&self) -> String {
        let trimmed = self.0.strip_prefix(SLASH_SEPARATOR).unwrap_or(self.0);
        let trimmed = trimmed.replace(SLASH_SEPARATOR, "_");
        let trimmed = trimmed.replace("-", "_");
        "minio_".to_string() + &trimmed
    }

    // isDescendantOf returns true if it is a descendant of (or the same as)
    // `ancestor`.
    //
    // For example:
    //
    //	 	/a, /a/b, /a/b/c are all descendants of /a.
    //		/abc or /abd/a are not descendants of /ab.
    pub fn is_descendant_of(&self, arg: &str) -> bool {
        let mut arg = arg.to_string();
        let descendant = self.0;
        if descendant == arg {
            return true;
        }
        if arg.len() >= descendant.len() {
            return false;
        }
        if !arg.ends_with(SLASH_SEPARATOR) {
            arg += SLASH_SEPARATOR;
        }
        descendant.starts_with(arg.as_str())
    }
}

/// MetricType - represents the type of a metric.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MetricType {
    /// A counter metric.
    #[default]
    Counter,
    /// A gauge metric.
    Gauge,
}

// rangeL - represents a range label.
pub const RANGE_L: &str = "range";

pub fn metric_type_string(metric_type: MetricType) -> String {
    match metric_type {
        MetricType::Counter => "counter".to_string(),
        MetricType::Gauge => "gauge".to_string(),
    }
}

pub fn metric_type_to_prom(metric_type: MetricType) -> prom::Kind {
    match metric_type {
        MetricType::Counter => prom::Kind::Counter,
        MetricType::Gauge => prom::Kind::Gauge,
    }
}

/// MetricDescriptor - represents a metric descriptor.
#[derive(Debug, Clone, Default)]
pub struct MetricDescriptor {
    pub name: MetricName,
    pub type_: MetricType,
    pub help: String,
    pub variable_labels: Vec<String>,

    // managed values follow:
    pub label_set: Option<HashSet<String>>,
}

impl MetricDescriptor {
    pub fn get_label_set(&mut self) -> &HashSet<String> {
        if self.label_set.is_some() {
            return self.label_set.as_ref().unwrap();
        }
        let mut ls: HashSet<String> = HashSet::with_capacity(self.variable_labels.len());
        for label in &self.variable_labels {
            ls.insert(label.clone());
        }
        self.label_set = Some(ls);
        self.label_set.as_ref().unwrap()
    }

    pub fn to_prom_name(&self, name_prefix: &str) -> String {
        prom::fq_name(name_prefix, "", self.name.as_ref())
    }

    pub fn to_prom_desc(&self, name_prefix: &str, extra_labels: &HashMap<String, String>) -> prom::Desc {
        prom::Desc::new(self.to_prom_name(name_prefix), self.help.clone(), self.variable_labels.clone(), extra_labels.clone())
            .expect("metric descriptor")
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

#[derive(Debug, Clone, Default)]
pub struct MetricValue {
    pub labels: HashMap<String, String>,
    pub value: f64,
}

/// MetricValues - type to set metric values retrieved while loading metrics. A
/// value of this type is passed to the `MetricsLoaderFn`.
#[derive(Debug, Clone, Default)]
pub struct MetricValues {
    pub values: HashMap<MetricName, Vec<MetricValue>>,
    pub descriptors: HashMap<MetricName, MetricDescriptor>,
}

pub fn new_metric_values(descriptors: HashMap<MetricName, MetricDescriptor>) -> MetricValues {
    MetricValues {
        values: HashMap::with_capacity(descriptors.len()),
        descriptors: descriptors,
    }
}

impl MetricValues {
    /// ToPromMetrics - converts the internal metric values to Prometheus
    /// adding the given name prefix. The extraLabels are added to each metric as
    /// constant labels.
    pub fn to_prom_metrics(&self, name_prefix: &str, extra_labels: &HashMap<String, String>) -> Vec<prom::Sample> {
        let mut metrics: Vec<prom::Sample> = Vec::with_capacity(self.values.len());
        for (metric_name, mv) in &self.values {
            let desc = self.descriptors.get(metric_name).cloned().unwrap_or_default();
            let prom_name = desc.to_prom_name(name_prefix);
            for sample in mv {
                // labelValues is in the same order as the variable labels in the
                // descriptor.
                let label_values: Vec<String> = desc.variable_labels.iter().map(|k| sample.labels.get(k).cloned().unwrap_or_default()).collect();
                metrics.push(
                    prom::Sample::new(prom_name.clone(), desc.help.clone(), metric_type_to_prom(desc.type_), sample.value)
                        .labels(&desc.variable_labels, &label_values)
                        .const_labels(extra_labels),
                );
            }
        }
        metrics
    }

    /// Set - sets a metric value along with any provided labels. It is used only
    /// with Gauge and Counter metrics.
    ///
    /// If the MetricName given here is not present in the `MetricsGroup`'s
    /// descriptors, this function panics.
    ///
    /// Panics if `labels` is not a list of ordered label name and label value pairs
    /// or if all labels for the metric are not provided.
    pub fn set(&mut self, name: impl Into<MetricName>, value: f64, labels: &[&str]) {
        let name: MetricName = name.into();
        let mut desc = self.descriptors.get(&name).cloned().unwrap_or_else(|| panic!("metric has no description: {name}"));

        assert!(labels.len().is_multiple_of(2), "labels must be a list of ordered key-value pairs");

        let valid_labels = desc.get_label_set().clone();
        let mut label_map: HashMap<String, String> = HashMap::with_capacity(labels.len() / 2);
        let mut i = 0;
        while i < labels.len() {
            assert!(valid_labels.contains(labels[i]), "invalid label: {} (metric: {})", labels[i], name);
            label_map.insert(labels[i].to_string(), labels[i + 1].to_string());
            i += 2;
        }

        assert!(labels.len() / 2 == valid_labels.len(), "not all labels were given values");

        let series = self.values.entry(name.clone()).or_insert_with(|| Vec::with_capacity(1));
        // If valid non zero value set the metrics
        if value > 0.0 {
            series.push(MetricValue {
                labels: label_map,
                value: value,
            });
        }
    }

    /// SetHistogram - sets values for the given MetricName using the provided
    /// histogram.
    ///
    /// `filterByLabels` is a map of label names to list of allowed label values to
    /// filter by. Note that this filtering happens before any renaming of labels.
    ///
    /// `renameLabels` is a map of label names to rename. The keys are the original
    /// label names and the values are the new label names.
    ///
    /// `bucketFilter` is a list of bucket values to filter. If this is non-empty,
    /// only metrics for the given buckets are added.
    ///
    /// `extraLabels` are additional labels to add to each metric. They are ordered
    /// label name and value pairs.
    pub fn set_histogram(&mut self, name: impl Into<MetricName>, hist: &prom::HistogramVec, selection: &HistogramSelection<'_>) {
        let name: MetricName = name.into();
        if !self.descriptors.contains_key(&name) {
            panic!("{}", format!("metric has no description: {name}"));
        }
        let metrics_v2 = get_histogram_metrics(hist, MetricDescription::default(), false, false);
        for metric in metrics_v2 {
            // If a bucket filter is provided, only add metrics for the given
            // buckets.
            if !selection.bucket_filter.is_empty()
                && !selection.bucket_filter.contains(&metric.variable_labels.get("bucket").cloned().unwrap_or_default())
            {
                continue;
            }

            let mut labels: Vec<String> = Vec::with_capacity(metric.variable_labels.len() * 2);
            for (label_name, label_value) in &metric.variable_labels {
                labels.push(selection.rename_labels.get(label_name).unwrap_or(label_name).clone());
                labels.push(label_value.clone());
            }
            labels.extend(selection.extra_labels.iter().map(|label| label.to_string()));
            // If valid non zero value set the metrics
            if metric.value > 0.0 {
                let label_refs: Vec<&str> = labels.iter().map(std::string::String::as_str).collect();
                self.set(name.clone(), metric.value, &label_refs);
            }
        }
    }
}

/// Which metrics of a histogram `set_histogram` sets and how: the labels it renames (old name to new name), the buckets
/// it is restricted to (all when empty) and the labels (name and value pairs) it appends to each metric.
pub struct HistogramSelection<'a> {
    pub rename_labels: &'a HashMap<String, String>,
    pub bucket_filter: &'a [String],
    pub extra_labels: &'a [&'a str],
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

/// MetricsLoaderFn - represents a function to load metrics from the
/// metricsCache.
///
/// Note that returning an error here will cause the Metrics handler to return a
/// 500 Internal Server Error.
pub type MetricsLoaderFn = Arc<dyn Fn(&Ctx, &mut MetricValues, &MetricsCache) -> Result<()> + Send + Sync>;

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

/// BucketMetricsLoaderFn - represents a function to load metrics from the
/// metricsCache and the system for a given list of buckets.
///
/// Note that returning an error here will cause the Metrics handler to return a
/// 500 Internal Server Error.
pub type BucketMetricsLoaderFn = Arc<dyn Fn(&Ctx, &mut MetricValues, &MetricsCache, &[String]) -> Result<()> + Send + Sync>;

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

/// The loader of a metrics group: a plain group loads its metrics, a bucket group loads them for a list of buckets.
pub enum Loader {
    Plain(MetricsLoaderFn),
    Bucket(BucketMetricsLoaderFn),
}

/// MetricsGroup - represents a group of metrics. It includes a `MetricsLoaderFn`
/// function that provides a way to load the metrics from the system. The metrics
/// are cached and refreshed after a given timeout.
///
/// For metrics with a `bucket` dimension, a list of buckets argument is required
/// to collect the metrics.
///
/// It implements the prometheus.Collector interface for metric groups without a
/// bucket dimension. For metric groups with a bucket dimension, use the
/// `GetBucketCollector` method to get a `BucketCollector` that implements the
/// prometheus.Collector interface.
pub struct MetricsGroup {
    /// Path (relative to the Metrics v3 base endpoint) at which this group of
    /// metrics is served. This value is converted into a metric name prefix
    /// using `.metricPrefix()` and is added to each metric returned.
    pub collector_path: CollectorPath,
    /// List of all metric descriptors that could be returned by the loader.
    pub descriptors: Vec<MetricDescriptor>,
    /// (Optional) Extra (constant) label KV pairs to be added to each metric in
    /// the group.
    pub extra_labels: HashMap<String, String>,

    /// The function that loads the metrics. The metrics it returns must be present in the `Descriptors` list.
    pub loader: Loader,

    /// Cache for all metrics groups. Set via `.SetCache` method.
    pub cache: Option<Arc<MetricsCache>>,

    // managed values follow:

    /// map of metric descriptors by metric name.
    pub descriptor_map: HashMap<MetricName, MetricDescriptor>,

    /// For bucket metrics, the list of buckets is stored here. It is used in the
    /// Collect() call. This is protected by the `bucketsLock`.
    pub buckets_lock: parking_lot::Mutex<()>,
    pub buckets: parking_lot::RwLock<Vec<String>>,

    /// The Prometheus descriptors of the group, built on first use (after `AddExtraLabels`).
    pub descs: std::sync::OnceLock<Vec<prom::Desc>>,
}

#[cfg(test)]
pub mod tests;
