//! The metric groups of v3: their construction, their descriptors and names, the bucket list of a bucket group and what a
//! scrape of a group makes of its loader.

use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use s3lite_service_core::cmd::BucketMetricsLoaderFn;
use s3lite_service_core::cmd::CollectorPath;
use std::collections::HashMap;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use s3lite_service_core::cmd::MetricsGroup;
use s3lite_service_core::cmd::MetricsLoaderFn;
use anyhow::anyhow;
use crate::new_bucket_metrics_group;
use crate::new_gauge_md;
use crate::new_metrics_cache;
use crate::new_metrics_group;
fn level_loader() -> MetricsLoaderFn {
    Arc::new(|_ctx: &Ctx, metrics: &mut MetricValues, _cache: &MetricsCache| {
        metrics.set("level", 4.0, &["pool", "1"]);
        Ok(())
    })
}

fn level_group() -> MetricsGroup {
    new_metrics_group(CollectorPath("/test/level"), vec![new_gauge_md("level", "The level of a pool", &["pool"])], level_loader())
}

fn bucket_group() -> MetricsGroup {
    let loader: BucketMetricsLoaderFn = Arc::new(|_ctx: &Ctx, metrics: &mut MetricValues, _cache: &MetricsCache, buckets: &[String]| {
        for (position, bucket) in buckets.iter().enumerate() {
            metrics.set("size", (position + 1) as f64 * 10.0, &["bucket", bucket]);
        }
        Ok(())
    });
    new_bucket_metrics_group(CollectorPath("/bucket/size"), vec![new_gauge_md("size", "The size of a bucket", &["bucket"])], loader)
}

fn cached(mut group: MetricsGroup) -> MetricsGroup {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    group.set_cache(new_metrics_cache(app));
    group
}

#[test]
fn a_group_knows_whether_it_is_a_bucket_group() {
    assert!(!level_group().is_bucket_metrics_group());
    assert!(bucket_group().is_bucket_metrics_group());
}

#[test]
#[should_panic(expected = "Descriptors must be set")]
fn a_group_without_descriptors_is_a_bug() {
    new_metrics_group(CollectorPath("/test/empty"), Vec::new(), level_loader());
}

#[test]
fn the_extra_labels_of_a_group_are_name_value_pairs() {
    let mut group = level_group();
    group.add_extra_labels(&["server", "node-1", "zone", "a"]);
    assert_eq!(group.extra_labels, HashMap::from([("server".to_string(), "node-1".to_string()), ("zone".to_string(), "a".to_string())]));
}

#[test]
#[should_panic(expected = "Labels must be an ordered list of name value pairs")]
fn extra_labels_without_a_value_are_a_bug() {
    level_group().add_extra_labels(&["server"]);
}

#[test]
fn the_fully_qualified_name_of_a_metric_is_known_for_the_metrics_of_the_group_only() {
    let group = level_group();
    assert_eq!(group.metric_fqn("level"), "minio_test_level_level");
    assert_eq!(group.metric_fqn("unknown"), "");
}

#[test]
fn a_group_describes_its_metrics_with_the_extra_labels_as_constant_labels() {
    let mut group = level_group();
    group.add_extra_labels(&["server", "node-1"]);
    let descriptions = group.describe();
    assert_eq!(descriptions.len(), 1);
    assert_eq!(descriptions[0].fq_name, "minio_test_level_level");
    assert_eq!(descriptions[0].help, "The level of a pool");
    assert_eq!(descriptions[0].variable_labels, ["pool"]);
    assert_eq!(descriptions[0].const_label_pairs.len(), 1);
}

#[test]
fn a_scrape_of_a_group_runs_its_loader_and_exports_the_values_with_the_extra_labels() {
    let mut group = cached(level_group());
    group.add_extra_labels(&["server", "node-1"]);
    let samples = group.collect_samples();
    assert_eq!(samples.len(), 1);
    assert_eq!((samples[0].name.as_str(), samples[0].value), ("minio_test_level_level", 4.0));
    assert_eq!(samples[0].labels, [("pool".to_string(), "1".to_string()), ("server".to_string(), "node-1".to_string())]);
}

#[test]
fn the_collector_of_a_group_answers_with_its_families_and_describes_them_once() {
    let group = cached(level_group());
    assert_eq!(prom::Collector::desc(&group).len(), 1);
    assert_eq!(prom::Collector::desc(&group).len(), 1, "the descriptors are built on first use");
    let families = prom::Collector::collect(&group);
    assert_eq!(families.len(), 1);
    assert_eq!(families[0].name(), "minio_test_level_level");
}

#[test]
fn a_bucket_group_loads_the_buckets_that_were_set_and_the_lock_is_released_afterwards() {
    let group = cached(bucket_group());
    let unlock = group.lock_and_set_buckets(vec!["alpha".to_string(), "beta".to_string()]);
    let mut samples = group.collect_samples();
    samples.sort_by(|left, right| left.value.total_cmp(&right.value));
    assert_eq!(samples.iter().map(|sample| (sample.labels[0].1.as_str(), sample.value)).collect::<Vec<_>>(), [("alpha", 10.0), ("beta", 20.0)]);
    assert!(group.buckets_lock.try_lock().is_none(), "the buckets stay set until the caller unlocks");
    unlock();
    assert!(group.buckets_lock.try_lock().is_some());
    assert_eq!(*group.buckets.read(), ["alpha", "beta"]);
}

#[test]
#[should_panic]
fn a_group_whose_loader_fails_fails_the_scrape() {
    let loader: MetricsLoaderFn = Arc::new(|_ctx: &Ctx, metrics: &mut MetricValues, _cache: &MetricsCache| {
        metrics.set("level", 2.0, &["pool", "0"]);
        Err(anyhow!("the backend is down"))
    });
    let group = cached(new_metrics_group(CollectorPath("/test/failing"), vec![new_gauge_md("level", "The level", &["pool"])], loader));
    group.collect_samples();
}
