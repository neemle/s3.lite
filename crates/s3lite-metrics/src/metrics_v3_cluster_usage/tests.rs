//! The v3 usage metrics of one bucket: its totals, its quota and its distributions.

use s3lite_ctx::Ctx;
use crate::metrics_v3_cluster_usage::set_usage_of_bucket;
use crate::metrics_v3_cluster_usage::set_bucket_usage_metrics;
use crate::*;
use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use s3lite_types::cmd::BucketUsageInfo;
use crate::CLUSTER_USAGE_BUCKETS_COLLECTOR_PATH;
use std::collections::HashMap;
use s3lite_service_core::cmd::MetricValues;
use s3lite_admin_types as admin_types;
use anyhow::anyhow;
use crate::new_metric_groups;
use s3lite_service_core::cmd::new_metric_values;
fn fresh() -> MetricValues {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let collection = new_metric_groups(app);
    new_metric_values(collection.mg_map[&CLUSTER_USAGE_BUCKETS_COLLECTOR_PATH].descriptor_map.clone())
}

fn usage() -> BucketUsageInfo {
    BucketUsageInfo {
        size: 1_000,
        objects_count: 4,
        versions_count: 6,
        delete_markers_count: 2,
        object_sizes_histogram: HashMap::from([("LESS_THAN_1024_B".to_string(), 4)]),
        object_versions_histogram: HashMap::from([("SINGLE_VERSION".to_string(), 3)]),
        ..Default::default()
    }
}

fn values(metrics: &MetricValues, name: &str) -> Vec<f64> {
    metrics.values.get(name).map(|samples| samples.iter().map(|sample| sample.value).collect()).unwrap_or_default()
}

#[test]
fn a_bucket_without_a_quota_reports_its_totals_and_distributions() {
    let mut metrics = fresh();
    set_bucket_usage_metrics(&mut metrics, "alpha", &usage(), 0);
    assert_eq!((values(&metrics, "total_bytes"), values(&metrics, "objects_count"), values(&metrics, "versions_count"), values(&metrics, "delete_markers_count")), (vec![1_000.0], vec![4.0], vec![6.0], vec![2.0]));
    assert!(values(&metrics, "quota_total_bytes").is_empty());
    assert_eq!(values(&metrics, "object_size_distribution"), vec![4.0]);
    assert_eq!(values(&metrics, "object_version_count_distribution"), vec![3.0]);
}

#[test]
fn a_bucket_with_a_quota_reports_it_too() {
    let mut metrics = fresh();
    set_bucket_usage_metrics(&mut metrics, "alpha", &usage(), 4_096);
    assert_eq!(values(&metrics, "quota_total_bytes"), vec![4_096.0]);
    assert_eq!(metrics.values["quota_total_bytes"][0].labels["bucket"], "alpha");
}

#[test]
fn a_bucket_whose_quota_cannot_be_retrieved_is_logged_and_left_out() {
    let mut metrics = fresh();
    set_usage_of_bucket(&Ctx::background(), &mut metrics, ("alpha", &usage()), Err(anyhow!("the metadata is gone")));
    assert!(metrics.values.is_empty());
}

#[test]
fn the_quota_of_a_bucket_is_the_size_of_its_hard_quota() {
    let hard = admin_types::BucketQuota { type_: admin_types::HARD_QUOTA, size: 2_048, ..Default::default() };
    let mut metrics = fresh();
    set_usage_of_bucket(&Ctx::background(), &mut metrics, ("alpha", &usage()), Ok(Some(Arc::new(hard))));
    assert_eq!(values(&metrics, "quota_total_bytes"), vec![2_048.0]);
    let mut without = fresh();
    set_usage_of_bucket(&Ctx::background(), &mut without, ("alpha", &usage()), Ok(None));
    assert!(values(&without, "quota_total_bytes").is_empty());
}
