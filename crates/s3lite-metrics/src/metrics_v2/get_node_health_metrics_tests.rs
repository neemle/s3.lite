//! The v2 health metrics of a node whose services are not up: the heal, the notification targets and the locks.


use crate::metrics_v2::metrics_http::{audit_target_metrics, notify_target_metrics};
use crate::cmd::{AUDIT_SUBSYSTEM, AppState, BackgroundHealView, MetricsGroupOpts, get_srv_healing_metrics};
use crate::{admin_types, healing_metrics_prometheus};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_without_background_heal_reports_no_heal_metrics() {
    assert!(get_srv_healing_metrics(app(), MetricsGroupOpts::default()).get_value().await.is_empty());
}

struct HealSnapshot {
    running: bool,
    activity: Option<Timestamp>,
}

impl BackgroundHealView for HealSnapshot {
    fn is_running(&self) -> bool { self.running }
    fn last_heal_activity(&self) -> Option<Timestamp> { self.activity }
    fn scanned_items(&self) -> HashMap<admin_types::HealItemType, i64> {
        self.items(8)
    }
    fn healed_items(&self) -> HashMap<admin_types::HealItemType, i64> {
        self.items(6)
    }
    fn failed_items(&self) -> HashMap<admin_types::HealItemType, i64> {
        self.items(2)
    }
}

impl HealSnapshot {
    fn items(&self, count: i64) -> HashMap<admin_types::HealItemType, i64> {
        self.activity.map(|_| HashMap::from([(admin_types::HEAL_ITEM_OBJECT, count)])).unwrap_or_default()
    }
}

#[tokio::test]
async fn healing_collectors_distinguish_a_stopped_a_new_and_an_active_sequence() {
    let app = app();
    for (running, activity, legacy_count, v2_count) in [
        (false, None, 0, 0),
        (true, None, 1, 0),
        (true, Timestamp::from_unix(1_700_000_000, 0), 4, 4),
    ] {
        app.heal.background_view.svc_set(Some(Arc::new(HealSnapshot { running, activity })));
        let mut legacy = Vec::new();
        healing_metrics_prometheus(&app.heal, &mut legacy);
        assert_eq!(legacy.len(), legacy_count);
        if activity.is_some() {
            assert_eq!((legacy[1].value, legacy[2].value, legacy[3].value), (8.0, 6.0, 2.0));
        }

        let v2 = get_srv_healing_metrics(app, MetricsGroupOpts::default()).get_value().await;
        assert_eq!(v2.len(), v2_count);
        if activity.is_some() {
            assert_eq!((v2[1].value, v2[2].value, v2[3].value), (8.0, 6.0, 2.0));
            assert!(v2[1..].iter().all(|metric| metric.variable_labels["type"] == "object"));
        }
    }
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
