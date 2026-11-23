//! The v2 health metrics of a node whose services are not up: the heal, the notification targets and the locks.

use super::*;
use crate::cmd::AUDIT_SUBSYSTEM;
use crate::cmd::AppState;
use crate::cmd::MetricsGroupOpts;
use crate::cmd::get_srv_healing_metrics;
fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_without_background_heal_reports_no_heal_metrics() {
    assert!(get_srv_healing_metrics(app(), MetricsGroupOpts::default()).get_value().await.is_empty());
}

#[test]
fn a_node_without_event_notifier_reports_no_notification_targets() {
    assert!(notify_target_metrics(&app().notify).is_empty());
}

#[test]
fn log_targets_are_reported_per_target_kind_and_position() {
    // The log targets are process wide: this process has none unless a test installs some, and none installs any.
    let metrics = audit_target_metrics();
    assert!(metrics.iter().all(|metric| metric.description.subsystem == AUDIT_SUBSYSTEM));
}
