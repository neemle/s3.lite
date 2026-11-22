//! The scanner and lifecycle metrics of a node, and the IAM metrics that need no running IAM.

use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::MetricV2;
use crate::get_ilm_node_metrics;
use crate::get_scanner_node_metrics;
fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn value_of(metrics: &[MetricV2], subsystem: &str, name: &str) -> Option<f64> {
    metrics.iter().find(|metric| metric.description.subsystem == subsystem && metric.description.name == name).map(|metric| metric.value)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_scanner_group_counts_the_lifecycle_actions_that_happened() {
    let app = app();
    app.scanner.scanner_metrics.time_ilm(lifecycle::DELETE_ACTION)(3);
    app.scanner.scanner_metrics.time_ilm(lifecycle::DELETE_ACTION)(2);
    let metrics = get_scanner_node_metrics(app).get_value().await;
    assert_eq!(value_of(&metrics, "ilm", "action_count_delete_action"), Some(5.0));
    assert_eq!(metrics.iter().filter(|metric| metric.description.name.starts_with("action_count_")).count(), 1, "an action that did not happen is not reported");
    assert_eq!(value_of(&metrics, "scanner", "objects_scanned"), Some(0.0));
    assert_eq!(value_of(&metrics, "scanner", "bucket_scans_started"), Some(0.0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lifecycle_group_reports_the_queues_at_zero_while_their_states_are_down() {
    let metrics = get_ilm_node_metrics(app()).get_value().await;
    for name in ["expiry_pending_tasks", "expiry_missed_tasks", "expiry_num_workers", "transition_pending_tasks", "transition_active_tasks", "transition_missed_immediate_tasks"] {
        assert_eq!(value_of(&metrics, "ilm", name), Some(0.0), "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lifecycle_group_reports_the_incomplete_expiries_by_reason() {
    let app = app();
    app.ilm.ilm_incomplete.add("locked");
    app.ilm.ilm_incomplete.add("locked");
    let metrics = get_ilm_node_metrics(app).get_value().await;
    let locked = metrics.iter().find(|metric| metric.description.name == "expiry_incomplete_total" && metric.variable_labels["reason"] == "locked");
    assert_eq!(locked.map(|metric| metric.value), Some(2.0));
}
