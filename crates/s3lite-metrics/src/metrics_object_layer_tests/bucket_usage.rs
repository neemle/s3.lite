use super::app_with_storage;
use crate::{
    AppState, BucketQuotaQueries, CLUSTER_USAGE_BUCKETS_COLLECTOR_PATH, CollectorPath, MetricsGroupOpts,
    bucket_usage_metrics_prometheus, get_bucket_usage_metrics, get_cluster_usage_metrics, new_metric_groups,
};
use anyhow::{Result, bail};
use s3lite_admin_types::{BucketQuota, HARD_QUOTA};
use s3lite_ctx::Ctx;
use s3lite_types::cmd::BucketUsageInfo;
use std::sync::Arc;

pub(super) const PHOTOS_SCAN: &[u8] = br#"{
    "lastUpdate": "2026-11-01T00:00:00Z",
    "bucketsUsageInfo": {
        "photos": {
            "size": 512, "objectsCount": 2, "versionsCount": 3,
            "objectsSizesHistogram": {"LESS_THAN_1024_B": 2},
            "objectsVersionsHistogram": {"SINGLE_VERSION": 1}
        }
    }
}"#;

struct PhotoQuota;

s3lite_service_core::impl_hub_any!(PhotoQuota);

#[async_trait::async_trait]
impl BucketQuotaQueries for PhotoQuota {
    async fn get_value(&self, _: &Ctx, bucket: &str) -> Result<Option<Arc<BucketQuota>>> {
        assert_eq!(bucket, "photos");
        Ok(Some(Arc::new(BucketQuota {
            type_: HARD_QUOTA,
            size: 4096,
            ..Default::default()
        })))
    }

    async fn get_bucket_usage_info(&self, _: &Ctx, _: &str) -> BucketUsageInfo {
        panic!("the scanner already supplied usage")
    }

    async fn enforce_quota_hard(&self, _: &Ctx, _: &str, _: i64) -> Result<()> {
        bail!("a scrape must never enforce a write quota")
    }
}

#[tokio::test]
async fn v2_usage_groups_leave_out_missing_and_unreadable_scans() {
    for scan in [None, Some(b"{truncated".as_slice())] {
        let app = app_with_storage(scan);
        assert!(
            get_cluster_usage_metrics(app, MetricsGroupOpts::default())
                .get_value()
                .await
                .is_empty()
        );
        assert!(
            get_bucket_usage_metrics(app, MetricsGroupOpts::default())
                .get_value()
                .await
                .is_empty()
        );
    }
}

#[tokio::test]
async fn v2_usage_groups_publish_scan_totals_and_the_bucket_quota() {
    let app = app_with_storage(Some(PHOTOS_SCAN));
    app.buckets.bucket_quota_sys.svc_set(Some(Arc::new(PhotoQuota)));
    super::replication::install_replication_report(app);

    let cluster = get_cluster_usage_metrics(app, MetricsGroupOpts::default())
        .get_value()
        .await;
    assert!(
        cluster
            .iter()
            .any(|metric| metric.description.name == "total_bytes" && metric.value == 512.0)
    );

    let bucket = get_bucket_usage_metrics(app, MetricsGroupOpts::default())
        .get_value()
        .await;
    for (description, value) in [
        (crate::get_bucket_usage_total_bytes_md(), 512.0),
        (crate::get_bucket_usage_quota_total_bytes_md(), 4096.0),
        (crate::get_rep_sent_bytes_md(crate::BUCKET_METRIC_NAMESPACE.get().into()), 128.0),
    ] {
        let metric = bucket
            .iter()
            .find(|metric| {
                metric.description.name == description.name && metric.description.subsystem == description.subsystem
            })
            .unwrap();
        assert_eq!(metric.value, value, "{}", description.name);
        assert_eq!(metric.variable_labels["bucket"], "photos");
    }
}

#[tokio::test]
async fn bucket_usage_keeps_capacity_but_omits_bucket_replication_in_site_mode() {
    let app = app_with_storage(Some(PHOTOS_SCAN));
    app.buckets.bucket_quota_sys.svc_set(Some(Arc::new(PhotoQuota)));
    super::site::enable_site_replication(app);

    let bucket = get_bucket_usage_metrics(app, MetricsGroupOpts::default())
        .get_value()
        .await;
    let usage = crate::get_bucket_usage_total_bytes_md();
    let replication = crate::get_rep_sent_bytes_md(crate::BUCKET_METRIC_NAMESPACE.get().into());
    assert!(bucket.iter().any(|metric| metric.description.name == usage.name
        && metric.value == 512.0
        && metric.variable_labels["bucket"] == "photos"));
    assert!(
        bucket
            .iter()
            .all(|metric| metric.description.subsystem != replication.subsystem)
    );
}

#[test]
fn legacy_bucket_scrape_omits_usage_until_it_has_a_readable_scan() {
    let uninitialized = AppState::new();
    let mut samples = Vec::new();
    bucket_usage_metrics_prometheus(&uninitialized.infra, &uninitialized.repl, &mut samples);
    assert!(samples.is_empty());
    for scan in [None, Some(b"{truncated".as_slice())] {
        let app = app_with_storage(scan);
        let mut samples = Vec::new();
        bucket_usage_metrics_prometheus(&app.infra, &app.repl, &mut samples);
        assert!(samples.is_empty());
    }
}

fn legacy_bucket_samples() -> Vec<s3lite_promkit::Sample> {
    let app = app_with_storage(Some(PHOTOS_SCAN));
    super::replication::install_replication_report(app);
    let mut samples = Vec::new();
    bucket_usage_metrics_prometheus(&app.infra, &app.repl, &mut samples);
    samples
}

#[test]
fn legacy_bucket_scrape_exports_usage_and_replication_sizes() {
    let samples = legacy_bucket_samples();
    assert_eq!(samples.len(), 6);
    for (suffix, value) in [
        ("usage_size", 512.0),
        ("objects_count", 2.0),
        ("replication_successful_size", 128.0),
        ("replication_received_size", 64.0),
    ] {
        let sample = samples.iter().find(|sample| sample.name.ends_with(suffix)).unwrap();
        assert_eq!(sample.value, value);
        assert!(
            sample
                .labels
                .iter()
                .any(|(name, value)| name == "bucket" && value == "photos")
        );
    }
}

#[test]
fn legacy_bucket_scrape_exports_object_size_and_version_histograms() {
    let samples = legacy_bucket_samples();
    for (label, range, count) in [
        ("object_size", "LESS_THAN_1024_B", 2.0),
        ("object_versions", "SINGLE_VERSION", 1.0),
    ] {
        let sample = samples
            .iter()
            .find(|sample| {
                sample
                    .labels
                    .iter()
                    .any(|(name, value)| name == label && value == range)
            })
            .unwrap();
        assert_eq!(sample.value, count);
    }
}

#[test]
fn registered_v3_usage_group_exports_bucket_sizes_and_the_configured_quota() {
    let app = app_with_storage(Some(PHOTOS_SCAN));
    app.buckets.bucket_quota_sys.svc_set(Some(Arc::new(PhotoQuota)));
    let groups = new_metric_groups(app);
    let samples = groups.mg_map[&CLUSTER_USAGE_BUCKETS_COLLECTOR_PATH].collect_samples();
    for (suffix, value) in [("total_bytes", 512.0), ("quota_total_bytes", 4096.0)] {
        let metric = format!("s3lite_cluster_usage_buckets_{suffix}");
        let sample = samples.iter().find(|sample| sample.name == metric).unwrap();
        assert_eq!(sample.value, value);
        assert!(
            sample
                .labels
                .iter()
                .any(|(name, value)| name == "bucket" && value == "photos")
        );
    }
}

#[test]
fn registered_v3_groups_report_version_distribution_and_scan_age() {
    let app = app_with_storage(Some(PHOTOS_SCAN));
    let groups = new_metric_groups(app);
    let objects = &groups.mg_map[&CollectorPath("/cluster/usage/objects")];
    let versions = objects.metric_fqn("version_count_distribution");
    let samples = objects.collect_samples();
    let sample = samples.iter().find(|sample| sample.name == versions).unwrap();
    assert_eq!(sample.value, 1.0);
    assert!(
        sample
            .labels
            .iter()
            .any(|(name, value)| name == "range" && value == "SINGLE_VERSION")
    );

    let scanner = groups.mg_map[&CollectorPath("/scanner")].collect_samples();
    assert!(
        scanner
            .iter()
            .any(|sample| sample.name.ends_with("last_activity_seconds") && sample.value > 0.0)
    );
}
