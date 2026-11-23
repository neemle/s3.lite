//! A v2 metrics group: it reports nothing while a service it depends on is not up, caches what it reads and hands out
//! copies of its metrics.

use s3lite_ctx::Ctx;
use crate::metrics;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_service_core::cmd::{
    BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries, BucketPolicyQueries,
    BucketQuotaQueries, BucketVersioningQueries, MetricsDependencies, service,
};
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, ReplicationStatsReports};
use std::borrow::Cow;
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use std::sync::atomic::Ordering;
use super::*;
use crate::cmd::AppState;
use std::sync::Arc;
use crate::cmd::DRIVE_SUBSYSTEM;
use std::time::Duration;
use crate::cmd::GAUGE_METRIC;
use crate::cmd::MetricDescription;
use crate::cmd::MetricV2;
use crate::cmd::MetricsGroupOpts;
use crate::cmd::MetricsGroupV2;
use crate::cmd::NODE_METRIC_NAMESPACE;
use crate::cmd::get_bucket_usage_last_scan_activity_md;
use crate::cmd::get_bucket_usage_quota_total_bytes_md;
use crate::cmd::get_cluster_buckets_total_md;
use crate::cmd::get_cluster_capacity_free_bytes_md;
use crate::cmd::get_cluster_capacity_total_bytes_md;
use crate::cmd::get_cluster_capacity_usage_bytes_md;
use crate::cmd::get_cluster_capacity_usage_free_bytes_md;
use crate::cmd::get_cluster_drives_offline_total_md;
use crate::cmd::get_cluster_drives_online_total_md;
use crate::cmd::get_cluster_drives_total_md;
use crate::cmd::get_node_drive_api_latency_md;
use crate::cmd::get_node_drive_availability_errors_md;
use crate::cmd::get_node_drive_free_bytes_md;
use crate::cmd::get_node_drive_io_errors_md;
use crate::cmd::get_node_drive_timeout_errors_md;
use crate::cmd::get_node_drive_total_bytes_md;
use crate::cmd::get_node_drive_used_bytes_md;
use crate::cmd::get_node_drive_waiting_iomd;
use crate::cmd::get_node_drives_free_inodes_md;
use crate::cmd::get_node_drives_offline_total_md;
use crate::cmd::get_node_drives_online_total_md;
use crate::cmd::get_node_drives_total_md;
use crate::cmd::get_node_rrs_parity_md;
use crate::cmd::get_node_standard_parity_md;
use crate::cmd::get_usage_last_scan_activity_md;
fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn counting_group(app: &'static AppState, options: MetricsGroupOpts, reads: &Arc<std::sync::atomic::AtomicU32>) -> MetricsGroupV2 {
    let mut group = MetricsGroupV2 { cache_interval: Duration::from_secs(60), metrics_group_opts: options, ..Default::default() };
    let reads = reads.clone();
    group.register_read(app, move |_ctx: Ctx| {
        let reads = reads.clone();
        async move {
            reads.fetch_add(1, Ordering::SeqCst);
            vec![MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE, DRIVE_SUBSYSTEM, Cow::Borrowed("used"), "Used", GAUGE_METRIC), 7.0)]
        }
    });
    group
}

#[test]
fn a_group_without_dependencies_is_always_up() {
    assert!(app().dependencies_are_up(&MetricsGroupOpts::default()));
}

#[test]
fn a_group_is_down_while_any_service_it_depends_on_is_not_up() {
    let app = app();
    let cases: [(&str, fn(&mut MetricsGroupOpts)); 8] = [
        ("the object layer", |options| options.depend_global_object_api = true),
        ("the authentication plugin", |options| options.depend_global_auth_n_plugin = true),
        ("site replication", |options| options.depend_global_site_replication_sys = true),
        ("the notification system", |options| options.depend_global_notification_sys = true),
        ("the KMS", |options| options.depend_global_kms = true),
        ("the IAM system", |options| options.depend_global_iam_sys = true),
        ("the lock server", |options| options.depend_global_lock_server = true),
        ("the bucket target system", |options| options.depend_bucket_target_sys = true),
    ];
    for (service, depend_on) in cases {
        let mut options = MetricsGroupOpts::default();
        depend_on(&mut options);
        assert!(!app.dependencies_are_up(&options), "{service} is not up");
    }
}

#[test]
fn a_distributed_deployment_and_site_replication_are_up_when_they_are_configured() {
    let app = app();
    let distributed = MetricsGroupOpts { depend_global_is_dist_erasure: true, ..Default::default() };
    assert!(!app.dependencies_are_up(&distributed));
    app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    assert!(app.dependencies_are_up(&distributed));
    // DEBT(DOS-103, stage 2): the enabled site replication needs the s3lite-site-repl system; covered by the services metrics tests
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_reads_once_per_interval_and_serves_the_cache_in_between() {
    let app = app();
    let reads = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let group = counting_group(app, MetricsGroupOpts::default(), &reads);
    for _ in 0..3 {
        let metrics = group.get_value().await;
        assert_eq!((metrics.len(), metrics[0].value), (1, 7.0));
    }
    assert_eq!(reads.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_whose_services_are_down_reports_nothing_and_reads_nothing() {
    let app = app();
    let reads = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let group = counting_group(app, MetricsGroupOpts { depend_global_object_api: true, ..Default::default() }, &reads);
    assert!(group.get_value().await.is_empty());
    assert_eq!(reads.load(Ordering::SeqCst), 0);
}

#[test]
fn a_copy_of_a_metric_is_independent_of_the_original() {
    let mut original = MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE, DRIVE_SUBSYSTEM, Cow::Borrowed("used"), "Used", GAUGE_METRIC), 7.0).labelled([("drive", "/d1".to_string())]);
    original.static_labels.insert("tier".to_string(), "hot".to_string());
    original.histogram_bucket_label = "le".to_string();
    original.histogram.insert("1".to_string(), 4);
    let mut copy = original.clone_();
    assert_eq!((copy.value, copy.histogram_bucket_label.as_str()), (7.0, "le"));
    assert_eq!(copy.description, original.description);
    assert_eq!((&copy.static_labels, &copy.variable_labels, &copy.histogram), (&original.static_labels, &original.variable_labels, &original.histogram));
    copy.variable_labels.insert("server".to_string(), "node-1".to_string());
    assert!(!original.variable_labels.contains_key("server"));
}

/// Asserts that every description is fully named as expected and has a help text.
fn assert_named(cases: Vec<(MetricDescription, &str)>) {
    for (description, expected) in cases {
        let name = s3lite_promkit::fq_name(&description.namespace, &description.subsystem, &description.name);
        assert_eq!(name, expected);
        assert!(!description.help.is_empty(), "{expected} has a help text");
    }
}

#[test]
fn the_cluster_capacity_descriptions_are_named_by_their_cluster_namespace() {
    assert_named(vec![
        (get_cluster_buckets_total_md(), "minio_cluster_bucket_total"),
        (get_cluster_capacity_total_bytes_md(), "minio_cluster_capacity_raw_total_bytes"),
        (get_cluster_capacity_free_bytes_md(), "minio_cluster_capacity_raw_free_bytes"),
        (get_cluster_capacity_usage_bytes_md(), "minio_cluster_capacity_usable_total_bytes"),
        (get_cluster_capacity_usage_free_bytes_md(), "minio_cluster_capacity_usable_free_bytes"),
    ]);
}

#[test]
fn the_drive_descriptions_are_named_by_their_cluster_or_node_namespace() {
    assert_named(vec![
        (get_node_drive_api_latency_md(), "minio_node_drive_latency_us"),
        (get_node_drive_used_bytes_md(), "minio_node_drive_used_bytes"),
        (get_node_drive_timeout_errors_md(), "minio_node_drive_errors_timeout"),
        (get_node_drive_io_errors_md(), "minio_node_drive_errors_ioerror"),
        (get_node_drive_availability_errors_md(), "minio_node_drive_errors_availability"),
        (get_node_drive_waiting_iomd(), "minio_node_drive_io_waiting"),
        (get_node_drive_free_bytes_md(), "minio_node_drive_free_bytes"),
        (get_cluster_drives_offline_total_md(), "minio_cluster_drive_offline_total"),
        (get_cluster_drives_online_total_md(), "minio_cluster_drive_online_total"),
        (get_cluster_drives_total_md(), "minio_cluster_drive_total"),
        (get_node_drives_offline_total_md(), "minio_node_drive_offline_total"),
        (get_node_drives_online_total_md(), "minio_node_drive_online_total"),
        (get_node_drives_total_md(), "minio_node_drive_total"),
        (get_node_drives_free_inodes_md(), "minio_node_drive_free_inodes"),
        (get_node_drive_total_bytes_md(), "minio_node_drive_total_bytes"),
    ]);
}

#[test]
fn the_parity_and_usage_descriptions_are_named_by_their_node_or_bucket_namespace() {
    assert_named(vec![
        (get_node_standard_parity_md(), "minio_node_storage_class_standard_parity"),
        (get_node_rrs_parity_md(), "minio_node_storage_class_rrs_parity"),
        (get_usage_last_scan_activity_md(), "minio_usage_last_activity_nano_seconds"),
        (get_bucket_usage_last_scan_activity_md(), "minio_bucket_usage_last_activity_nano_seconds"),
        (get_bucket_usage_quota_total_bytes_md(), "minio_bucket_quota_total_bytes"),
    ]);
}
