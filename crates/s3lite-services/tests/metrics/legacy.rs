//! The legacy endpoint (`/minio/prometheus/metrics`): the default registry with the collectors `init_metrics` registers.
//! The registry is process wide and takes the collectors once, so one node serves the whole scrape.
use crate::support::{Exposition, answered, node, scan_usage, store_raw_usage};
use s3lite_config::internal::config::api;
use s3lite_metrics::metrics::{METRICS_CONTENT_TYPE, init_metrics, metrics_legacy_scrape};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{ObjectIO, tele};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;

fn assert_capacity_and_drives(exposition: &Exposition) {
    assert!(exposition.value("minio_capacity_raw_total", &[]) > 0.0);
    assert!(exposition.value("minio_capacity_raw_free_total", &[]) > 0.0);
    assert!(exposition.value("minio_capacity_usable_total", &[]) > 0.0);
    assert!(exposition.value("minio_capacity_usable_free_total", &[]) > 0.0);
    assert_eq!(exposition.value("minio_drives_total", &[]), 4.0);
    assert_eq!(exposition.value("minio_disks_offline", &[]), 0.0);
    for name in ["disk_storage_total", "disk_storage_used", "disk_storage_available"] {
        assert_eq!(exposition.of(name).len(), 4, "{name}");
    }
    assert_eq!(exposition.kind("minio_capacity_raw_total"), Some("gauge"));
}

fn assert_nodes_version_and_traffic(exposition: &Exposition) {
    assert_eq!(exposition.value("minio_nodes_online", &[]), 1.0);
    assert_eq!(exposition.value("minio_nodes_offline", &[]), 0.0);
    assert_eq!(exposition.value("s3_rx_bytes_total", &[]), 10.0);
    assert_eq!(exposition.value("s3_tx_bytes_total", &[]), 20.0);
    assert_eq!(exposition.value("internode_rx_bytes_total", &[]), 30.0);
    assert_eq!(exposition.value("internode_tx_bytes_total", &[]), 40.0);
    assert_eq!(exposition.of("minio_version_info").len(), 1);
}

fn assert_requests(exposition: &Exposition) {
    let api = [("api", "legacygetobject")];
    assert_eq!(exposition.value("s3_requests_total", &api), 3.0);
    assert_eq!(exposition.value("s3_errors_total", &api), 1.0);
    assert_eq!(exposition.value("s3_canceled_total", &api), 1.0);
    assert_eq!(exposition.value("s3_requests_current", &[("api", "legacyputobject")]), 1.0);
}

fn assert_bucket_usage(exposition: &Exposition) {
    assert_eq!(exposition.value("bucket_usage_size", &[("bucket", "alpha")]), 2_005.0);
    assert_eq!(exposition.value("bucket_objects_count", &[("bucket", "alpha")]), 2.0);
    assert_eq!(exposition.value("bucket_replication_successful_size", &[("bucket", "alpha")]), 0.0);
    assert_eq!(exposition.value("bucket_replication_received_size", &[("bucket", "alpha")]), 0.0);
    let size = |range: &str| exposition.value("bucket_objects_histogram", &[("bucket", "alpha"), ("object_size", range)]);
    assert_eq!((size("LESS_THAN_1024_B"), size("BETWEEN_1024_B_AND_64_KB")), (1.0, 1.0));
    let versions: f64 = exposition.of("bucket_objects_histogram").iter().filter(|series| series.labels.contains_key("object_versions")).map(|series| series.value).sum();
    assert_eq!(versions, 2.0);
}

fn assert_time_to_first_byte(exposition: &Exposition) {
    assert_eq!(exposition.value("s3_ttfb_seconds_bucket", &[("api", "LegacyTtfb"), ("le", "0.5")]), 1.0);
    assert!(exposition.has("s3_ttfb_seconds_count") && exposition.has("s3_ttfb_seconds_sum"));
    assert_eq!(exposition.kind("s3_ttfb_seconds"), Some("histogram"));
}

fn assert_heal(exposition: &Exposition) {
    assert!(exposition.value("self_heal_time_since_last_activity", &[]) >= 3_000_000_000.0);
    assert_eq!(exposition.value("self_heal_objects_scanned", &[("type", "object")]), 5.0);
    assert_eq!(exposition.value("self_heal_objects_scanned", &[("type", "bucket")]), 2.0);
    assert_eq!(exposition.value("self_heal_objects_healed", &[("type", "object")]), 3.0);
    assert_eq!(exposition.value("self_heal_objects_heal_failed", &[("type", "metadata")]), 1.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_legacy_endpoint_serves_the_default_registry_with_what_the_node_holds() {
    let server = node("metrics-legacy").await;
    init_metrics(server.app);
    server.make_bucket("alpha").await;
    server.put_object("alpha", "one", b"hello").await;
    server.put_object("alpha", "two", &[3_u8; 2_000]).await;
    let before = Exposition::parse(&metrics_legacy_scrape().expect("the default registry is served"));
    assert!(!before.has("bucket_usage_size"), "the scanner has not run");
    scan_usage(&server).await;
    let tele = &server.app.tele;
    tele.conn_stats.inc_s3_input_bytes(10);
    tele.conn_stats.inc_s3_output_bytes(20);
    tele.conn_stats.inc_internode_input_bytes(30);
    tele.conn_stats.inc_internode_output_bytes(40);
    tele.http_stats.update_stats("LegacyGetObject", &answered(200, 20));
    tele.http_stats.update_stats("LegacyGetObject", &answered(404, 20));
    tele.http_stats.update_stats("LegacyGetObject", &answered(499, 20));
    tele.http_stats.current_s3_requests.inc("LegacyPutObject");
    tele.http_stats.update_stats("LegacyTtfb", &answered(200, 300));
    crate::heal_metrics::record_heal_activity(&server);
    let exposition = Exposition::parse(&metrics_legacy_scrape().expect("the default registry is served"));
    assert_capacity_and_drives(&exposition);
    assert_nodes_version_and_traffic(&exposition);
    assert_requests(&exposition);
    assert_bucket_usage(&exposition);
    assert_time_to_first_byte(&exposition);
    assert_heal(&exposition);
    store_raw_usage(&server, b"{ not the usage").await;
    let unreadable = Exposition::parse(&metrics_legacy_scrape().expect("the default registry is served"));
    assert!(!unreadable.has("bucket_usage_size"), "the usage of the scan cannot be read");
}

#[test]
fn the_exposition_has_the_prometheus_content_type() {
    assert_eq!(METRICS_CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8");
}
