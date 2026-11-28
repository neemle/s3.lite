use super::{
    load_plain,
    reported_when::{app, values},
};
use crate::internal::{
    event::{self, Event, Target, TargetID, TargetList},
    store,
};
use crate::{BucketMetadata, EventArgs, MetricsGroupOpts, NotificationRules, NotificationTargets};
use s3lite_ctx::Ctx;
use std::sync::Arc;

struct Notifier(Arc<TargetList>);

s3lite_service_core::impl_hub_any!(Notifier);

impl NotificationTargets for Notifier {
    fn target_list(&self) -> Arc<TargetList> {
        self.0.clone()
    }
    fn targets(&self) -> Vec<Arc<dyn Target>> {
        self.0.targets()
    }
    fn get_arn_list(&self) -> Vec<String> {
        panic!("metrics only read target statistics");
    }
    fn init_bucket_targets(&self) -> anyhow::Result<()> {
        panic!("metrics only read target statistics");
    }
}

impl NotificationRules for Notifier {
    fn set(&self, _: &str, _: &BucketMetadata) {
        panic!("metrics do not change rules");
    }
    fn add_rules_map(&self, _: &str, _: event::RulesMap) {
        panic!("metrics do not change rules");
    }
    fn remove_notification(&self, _: &str) {
        panic!("metrics do not change rules");
    }
    fn remove_all_bucket_targets(&self) {
        panic!("metrics do not change rules");
    }
    fn deliver_entry(&self, _: EventArgs) {
        panic!("metrics do not deliver events");
    }
}

struct WebhookTarget {
    id: TargetID,
    accepting: bool,
}

impl Target for WebhookTarget {
    fn id(&self) -> TargetID {
        self.id.clone()
    }
    fn is_active(&self) -> anyhow::Result<bool> {
        Ok(self.accepting)
    }
    fn save(&self, event: Event) -> anyhow::Result<()> {
        assert_eq!(event.event_name, event::OBJECT_CREATED_PUT);
        anyhow::ensure!(self.accepting, "webhook unavailable");
        Ok(())
    }
    fn send_from_store(&self, _: store::Key) -> anyhow::Result<()> {
        panic!("no persistent queue was configured");
    }
    fn close(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn store(&self) -> Option<&dyn store::Store<Event>> {
        None
    }
}

#[tokio::test]
async fn notification_groups_distinguish_the_event_from_its_target_deliveries() {
    let targets = event::new_target_list(&Ctx::background());
    let id = |id: &str| TargetID {
        id: id.into(),
        name: "webhook".into(),
    };
    let accepted = id("primary");
    let failed = id("backup");
    targets
        .add_entry(vec![
            Arc::new(WebhookTarget {
                id: accepted.clone(),
                accepting: true,
            }),
            Arc::new(WebhookTarget {
                id: failed.clone(),
                accepting: false,
            }),
        ])
        .unwrap();
    targets.deliver_entry(
        Event {
            event_name: event::OBJECT_CREATED_PUT,
            ..Default::default()
        },
        event::new_target_id_set(&[accepted, failed]),
        true,
    );
    let app = app();
    app.notify.event_notifier.svc_set(Some(Arc::new(Notifier(targets))));

    let v3 = load_plain(app, "/notification");
    assert_eq!(values(&v3, "events_sent_total"), [1.0]);
    assert_eq!(values(&v3, "events_errors_total"), [1.0]);
    assert!(values(&v3, "events_skipped_total").is_empty());

    let v2 = crate::get_notification_metrics(app, MetricsGroupOpts::default())
        .get_value()
        .await;
    let stat = |name, id| {
        v2.iter()
            .find(|metric| {
                metric.description.name == name
                    && metric
                        .variable_labels
                        .get("target_id")
                        .is_some_and(|target_id| target_id == id)
            })
            .unwrap()
    };
    assert_eq!(stat("target_failed_events", "primary").value, 0.0);
    assert_eq!(stat("target_failed_events", "backup").value, 1.0);
    for id in ["primary", "backup"] {
        assert_eq!(stat("target_total_events", id).value, 1.0);
        assert_eq!(stat("target_current_send_in_progress", id).value, 0.0);
        assert_eq!(stat("target_queue_length", id).value, 0.0);
    }
}
