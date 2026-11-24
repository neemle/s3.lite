//! Groups of the v3 metrics in states a healthy node is never in: no services yet, a usage file that cannot be read, a name
//! that starts with the colon of a listener without a host.
use crate::support::*;
use s3lite_services::admin_types;
use s3lite_services::cmd::*;

/// A node whose services are not up.
fn bare(name: &str) -> &'static AppState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    *app.cells.rt.local_node_name.write() = name.to_string();
    *app.cells.rt.srv_addr.write() = name.to_string();
    app
}

#[tokio::test(flavor = "multi_thread")]
async fn the_groups_of_services_that_are_not_up_report_nothing() {
    let server = node("metrics-v3-no-services").await;
    *server.app.notify.event_notifier.write() = None;
    let scrape = V3Scrape::of(&server);
    let notification = scrape.scrape("/notification", &[]).expect("the notification group");
    assert!(!notification.has("minio_notification_events_sent_total"), "{}", notification.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_usage_file_that_cannot_be_read_leaves_the_usage_and_the_bucket_replication_out() {
    let server = node("metrics-v3-raw-usage").await;
    server.make_bucket("alpha").await;
    store_raw_usage(&server, b"not json").await;
    let scrape = V3Scrape::of(&server);
    for path in ["/cluster/usage/objects", "/cluster/usage/buckets", "/bucket/replication"] {
        let exposition = scrape.scrape(path, &["alpha"]).unwrap_or_else(|| panic!("a group below {path}"));
        assert!(!exposition.has("minio_cluster_usage_objects_count") && !exposition.has("minio_cluster_usage_buckets_objects_count") && !exposition.has("minio_bucket_replication_last_minute_failed_bytes"), "{path}: {}", exposition.text);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_named_by_its_port_only_reports_under_that_name() {
    let app = bare(":9000");
    let realtime = collect_local_metrics(app, admin_types::METRICS_CPU, &CollectMetricsOpts::default()).await;
    assert_eq!(realtime.realtime_metrics.hosts, [":9000"]);
}
