//! A node whose services are not up: every scrape entry point answers with what is known without them, and the realtime
//! report is empty instead of failing.
use crate::support::{NODE_NAME, V3Scrape, bucket_scrape, cluster, node, refresh, scrape_source};
use s3lite_iam::AuthPorts;
use s3lite_metrics::metrics_realtime::collect_local_metrics;
use s3lite_metrics::metrics_resource::{init_metrics_resource, metrics_resource_handler};
use s3lite_metrics::metrics_v2::{init_metrics_v2, metrics_bucket_handler, metrics_node_handler, metrics_server_handler};
use s3lite_service_core::cmd::{AppState, CollectMetricsOpts};
use s3lite_testkit::services_server::TestServer;
use s3lite_xl_storage::host::XlStorageHost;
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
use s3lite_services::admin_types;

fn bare() -> &'static AppState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    *app.cells.rt.local_node_name.write() = NODE_NAME.to_string();
    *app.cells.rt.srv_addr.write() = NODE_NAME.to_string();
    app
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_without_services_reports_no_storage_and_no_usage_in_v2() {
    let app = bare();
    init_metrics_v2(app);
    init_metrics_resource(app);
    for source in [metrics_server_handler(&app.tele), metrics_node_handler(&app.tele), metrics_bucket_handler(&app.tele), metrics_resource_handler(&app.tele)] {
        let exposition = scrape_source(source).await;
        assert!(!exposition.has("minio_cluster_usage_total_bytes") && !exposition.has("minio_cluster_kms_online"));
    }
}

/// A node whose object layer is gone: the services that need it answer with nothing.
async fn node_without_objects(tag: &str) -> TestServer {
    let server = node(tag).await;
    *server.app.infra.objects.write() = None;
    server
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_without_an_object_layer_reports_no_storage_and_no_usage_in_v3() {
    let server = node_without_objects("metrics-bare-v3").await;
    let scrape = V3Scrape::of(&server);
    for path in ["/cluster", "/system", "/bucket", "/scanner", "/ilm", "/replication"] {
        if let Some(exposition) = scrape.scrape(path, &["alpha"]) {
            assert!(!exposition.has("minio_cluster_usage_total_bytes") && !exposition.has("minio_system_drive_total_bytes"), "{path}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_without_an_object_layer_has_no_drives_in_its_realtime_report() {
    let server = node_without_objects("metrics-bare-rt").await;
    let realtime = collect_local_metrics(server.app, admin_types::METRICS_DISK, &CollectMetricsOpts::default()).await;
    assert!(realtime.realtime_metrics.by_disk.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_without_an_object_layer_reports_no_usage_in_v2() {
    let server = node_without_objects("metrics-bare-v2").await;
    refresh(&server);
    assert!(!cluster(&server).await.has("minio_cluster_usage_total_bytes"));
    assert!(!bucket_scrape(&server).await.has("minio_bucket_usage_total_bytes"));
}
