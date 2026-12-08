//! A node that has not scanned anything yet and a node whose background heal never started: what they report.
use crate::support::*;
use s3lite_services::cmd::*;

fn bare() -> &'static AppState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    *app.cells.rt.local_node_name.write() = NODE_NAME.to_string();
    *app.cells.rt.srv_addr.write() = NODE_NAME.to_string();
    app
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_whose_background_heal_never_started_has_no_heal_metrics() {
    // the heal services of the state are not installed, and then installed with no sequence running
    for installed in [false, true] {
        let app = bare();
        if installed {
            drop(app.heal.background_heal_state());
        }
        let mut samples = Vec::new();
        healing_metrics_prometheus(&app.heal, &mut samples);
        assert!(samples.is_empty(), "installed: {installed}");
        init_metrics_v2(app);
        for source in [metrics_server_handler(&app.tele), metrics_node_handler(&app.tele), metrics_bucket_handler(&app.tele)] {
            let exposition = scrape_source(source).await;
            assert!(!exposition.has("s3lite_heal_time_last_activity_nano_seconds"), "installed: {installed}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_has_not_scanned_yet_reports_no_usage_in_any_group() {
    let server = node("metrics-unscanned").await;
    let scrape = V3Scrape::of(&server);
    for path in ["/cluster", "/cluster/usage/objects", "/cluster/usage/buckets", "/bucket", "/system", "/scanner", "/ilm", "/replication"] {
        if let Some(exposition) = scrape.scrape(path, &["alpha"]) {
            assert!(!exposition.has("s3lite_cluster_usage_total_bytes"), "{path}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bare_state_has_no_usage_and_no_storage_in_the_legacy_endpoint() {
    let app = bare();
    let mut samples = Vec::new();
    bucket_usage_metrics_prometheus(&app.infra, &app.repl, &mut samples);
    storage_metrics_prometheus(app, &mut samples);
    assert!(samples.is_empty(), "no object layer, no usage and no storage");
}
