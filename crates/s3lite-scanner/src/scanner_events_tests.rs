use crate::cmd::{AppState, BucketMetadata, EventArgs, NotificationRules, NotificationTargets};
use crate::internal::event;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(crate) struct ScannerEvents(pub(crate) Mutex<Vec<EventArgs>>);

s3lite_service_core::impl_hub_any!(ScannerEvents);

impl ScannerEvents {
    pub(crate) fn install(app: &AppState) -> Arc<Self> {
        let events = Arc::new(Self::default());
        *app.notify.event_notifier.write() = Some(events.clone());
        events
    }
}

impl NotificationTargets for ScannerEvents {
    fn target_list(&self) -> Arc<event::TargetList> { unreachable!() }
    fn targets(&self) -> Vec<Arc<dyn event::Target>> { unreachable!() }
    fn get_arn_list(&self) -> Vec<String> { unreachable!() }
    fn init_bucket_targets(&self) -> anyhow::Result<()> { unreachable!() }
}

impl NotificationRules for ScannerEvents {
    fn set(&self, _: &str, _: &BucketMetadata) { unreachable!() }
    fn add_rules_map(&self, _: &str, _: event::RulesMap) { unreachable!() }
    fn remove_notification(&self, _: &str) { unreachable!() }
    fn remove_all_bucket_targets(&self) { unreachable!() }

    fn deliver_entry(&self, args: EventArgs) {
        self.0.lock().unwrap().push(args);
    }
}
