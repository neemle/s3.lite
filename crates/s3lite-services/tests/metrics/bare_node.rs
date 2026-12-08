//! A node whose services are not up: every scrape entry point answers with what is known without them, and the realtime
//! report is empty instead of failing.
use crate::support::*;
use s3lite_services::admin_types;
use s3lite_services::cmd::*;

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
        assert!(!exposition.has("s3lite_cluster_usage_total_bytes") && !exposition.has("s3lite_cluster_kms_online"));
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
            assert!(!exposition.has("s3lite_cluster_usage_total_bytes") && !exposition.has("s3lite_system_drive_total_bytes"), "{path}");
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
    assert!(!cluster(&server).await.has("s3lite_cluster_usage_total_bytes"));
    assert!(!bucket_scrape(&server).await.has("s3lite_bucket_usage_total_bytes"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_without_a_notifier_and_a_transition_state_reports_the_rest_in_v3() {
    let server = node("metrics-bare-notifier").await;
    *server.app.notify.event_notifier.write() = None;
    *server.app.ilm.transition_state.write() = None;
    let scrape = V3Scrape::of(&server);
    for path in ["/cluster/notification", "/ilm"] {
        if let Some(exposition) = scrape.scrape(path, &[]) {
            assert!(!exposition.has("s3lite_ilm_transition_active_tasks"), "{path}");
        }
    }
}
