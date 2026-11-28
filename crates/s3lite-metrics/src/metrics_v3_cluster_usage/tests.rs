//! The v3 usage metrics of one bucket: its totals, its quota and its distributions.

use s3lite_ctx::Ctx;
use crate::metrics_v3_cluster_usage::{set_bucket_usage_metrics, set_usage_of_bucket};
use s3lite_service_core::cmd::{AppState, MetricValues, new_metric_values};
use std::sync::Arc;
use s3lite_types::cmd::BucketUsageInfo;
use crate::{CLUSTER_USAGE_BUCKETS_COLLECTOR_PATH, new_metric_groups};
use std::collections::HashMap;
use s3lite_admin_types as admin_types;
use anyhow::anyhow;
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

#[test]
fn cluster_usage_adds_bucket_totals_and_overlapping_histogram_ranges() {
    let usage_info = s3lite_types::cmd::DataUsageInfo {
        buckets_usage: [
            ("alpha".to_owned(), usage()),
            (
                "beta".to_owned(),
                BucketUsageInfo {
                    size: 225,
                    objects_count: 2,
                    versions_count: 5,
                    delete_markers_count: 1,
                    object_sizes_histogram: [
                        ("LESS_THAN_1024_B".to_owned(), 1),
                        ("BETWEEN_1024_B_AND_1_MB".to_owned(), 1),
                    ]
                    .into(),
                    object_versions_histogram: [
                        ("SINGLE_VERSION".to_owned(), 1),
                        ("BETWEEN_2_AND_10_VERSIONS".to_owned(), 1),
                    ]
                    .into(),
                    ..Default::default()
                },
            ),
        ]
        .into(),
        ..Default::default()
    };

    let totals = crate::ClusterUsage::of(&usage_info);

    assert_eq!(
        (
            totals.size,
            totals.objects_count,
            totals.versions_count,
            totals.delete_markers_count,
            totals.buckets_count
        ),
        (1_225, 6, 11, 3, 2)
    );
    assert_eq!(
        totals.object_sizes_histogram,
        HashMap::from([
            ("LESS_THAN_1024_B".to_owned(), 5),
            ("BETWEEN_1024_B_AND_1_MB".to_owned(), 1)
        ])
    );
    assert_eq!(
        totals.object_versions_histogram,
        HashMap::from([
            ("SINGLE_VERSION".to_owned(), 4),
            ("BETWEEN_2_AND_10_VERSIONS".to_owned(), 1)
        ])
    );
}

#[test]
fn bucket_usage_series_keep_the_same_histogram_range_separate_by_bucket() {
    let mut metrics = fresh();
    let mut second = usage();
    second.size = 600;
    second.object_sizes_histogram.insert("LESS_THAN_1024_B".to_owned(), 2);
    second.object_versions_histogram.insert("SINGLE_VERSION".to_owned(), 1);

    set_bucket_usage_metrics(&mut metrics, "alpha", &usage(), 0);
    set_bucket_usage_metrics(&mut metrics, "beta", &second, 0);

    for (name, range, expected) in [
        ("object_size_distribution", "LESS_THAN_1024_B", [4.0, 2.0]),
        ("object_version_count_distribution", "SINGLE_VERSION", [3.0, 1.0]),
    ] {
        let samples = &metrics.values[name];
        assert_eq!(samples.len(), 2);
        for ((bucket, expected), sample) in ["alpha", "beta"].into_iter().zip(expected).zip(samples) {
            assert_eq!(sample.labels.len(), 2);
            assert_eq!(sample.labels["bucket"], bucket);
            assert_eq!(sample.labels["range"], range);
            assert_eq!(sample.value, expected);
        }
    }
    assert_eq!(values(&metrics, "total_bytes"), [1_000.0, 600.0]);
}

#[test]
fn bucket_quota_series_uses_legacy_hard_quota_and_omits_unenforced_sizes() {
    let mut metrics = fresh();
    let ctx = Ctx::background();
    let legacy = admin_types::BucketQuota {
        type_: admin_types::HARD_QUOTA,
        quota: 1_536,
        ..Default::default()
    };
    let unenforced = admin_types::BucketQuota {
        size: 8_192,
        ..Default::default()
    };
    set_usage_of_bucket(&ctx, &mut metrics, ("legacy", &usage()), Ok(Some(Arc::new(legacy))));
    set_usage_of_bucket(
        &ctx,
        &mut metrics,
        ("unenforced", &usage()),
        Ok(Some(Arc::new(unenforced))),
    );

    let quota = &metrics.values["quota_total_bytes"];
    assert_eq!(quota.len(), 1);
    assert_eq!(quota[0].labels["bucket"], "legacy");
    assert_eq!(quota[0].value, 1_536.0);
    assert_eq!(values(&metrics, "total_bytes"), [1_000.0, 1_000.0]);
}
