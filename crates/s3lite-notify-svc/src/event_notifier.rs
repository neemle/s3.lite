//! The bucket event notifier: the notification targets, the notification rules of the buckets and the delivery of an event along them.
use s3lite_service_core::cmd::{
    AppState, BucketMetadata, EventArgs, HostPorts, NotificationRules, NotificationTargets, internal_log_if,
};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::collections::HashMap;
use std::sync::Arc;
use anyhow::Result;
use s3lite_service_core::internal::event;
use parking_lot::RwLock as RWMutex;

// EventNotifier - notifies external systems about events in s3.lite.
// TODO(port): Go mutates fields under the embedded sync.RWMutex through a shared pointer; callers
// holding Arc<EventNotifier> will need interior mutability (fix in compile pass).
pub struct EventNotifier {
    pub rw_mutex: RWMutex<()>,
    pub target_list: Arc<event::TargetList>,
    pub bucket_rules_map: RWMutex<HashMap<String, event::RulesMap>>,
    // The process state: the notification context holding the configured notification targets, the site region,
    // the API config and the server endpoint of the events.
    pub app: &'static AppState,
    pub host: HostPorts<'static>,
}

impl NotificationTargets for EventNotifier {
    fn target_list(&self) -> Arc<event::TargetList> {
        self.target_list.clone()
    }

    // Targets returns all the registered targets
    fn targets(&self) -> Vec<Arc<dyn event::Target>> {
        self.target_list.targets()
    }

    // GetARNList - returns available ARNs.
    fn get_arn_list(&self) -> Vec<String> {
        let mut arns: Vec<String> = vec![];
        // TODO(port): Go `evnot == nil` check; receiver is never nil in Rust
        let region = self.host.site.snapshot().region();
        for (tid, _) in self.target_list.target_map() {
            arns.push(tid.to_arn(&region).string());
        }

        arns
    }

    // InitBucketTargets - initializes event notification system from notification.xml of all buckets.
    fn init_bucket_targets(&self) -> Result<()> {
        self.target_list.add_entry(self.app.notify.notify_target_list.targets())?;
        let _ = self.target_list.initialize(std::thread::available_parallelism().map_or(1, std::num::NonZero::get)); // TODO: make this configurable (y4m4)
        Ok(())
    }

}

impl NotificationRules for EventNotifier {
    // Loads notification policies for all buckets into EventNotifier.
    fn set(&self, bucket: &str, metadata: &BucketMetadata) {
        let config = &metadata.notification_config;
        let Some(config) = config else { return };
        let region = self.host.site.snapshot().region();
        let mut config = (**config).clone();
        config.set_region(&region);
        if let Err(error) = config.ensure_valid(&region, &self.target_list) {
            // TODO(port): err.(*event.ErrARNNotFound) type assertion
            if s3lite_errkit::find::<_, event::ErrARNNotFound>(&error).is_none() {
                internal_log_if(&GLOBAL_CONTEXT, &error, &[]);
            }
        }
        self.add_rules_map(bucket, config.to_rules_map());
    }

    // AddRulesMap - adds rules map for bucket name.
    fn add_rules_map(&self, bucket_name: &str, rules_map: event::RulesMap) {
        // self.Lock(); defer self.Unlock()  -- TODO(port): &mut self already exclusive

        let rules_map = rules_map.duplicate();

        // Do not add for an empty rulesMap.
        if rules_map.is_empty() {
            self.bucket_rules_map.write().remove(bucket_name);
        } else {
            self.bucket_rules_map.write().insert(bucket_name.to_string(), rules_map);
        }
    }

    // RemoveNotification - removes all notification configuration for bucket name.
    fn remove_notification(&self, bucket_name: &str) {
        // self.Lock(); defer self.Unlock()

        self.bucket_rules_map.write().remove(bucket_name);
    }

    // RemoveAllBucketTargets - closes and removes all notification targets.
    fn remove_all_bucket_targets(&self) {
        // self.Lock(); defer self.Unlock()

        let mut target_id_set = event::new_target_id_set(&[]);
        for (k, _) in self.target_list.target_map() {
            target_id_set.insert(k);
        }
        self.target_list.remove_entries(&target_id_set);
    }

    // Send - sends the event to all registered notification targets
    fn deliver_entry(&self, args: EventArgs) {
        let _g = self.rw_mutex.read();
        let target_id_set = self.bucket_rules_map.read().get(&args.bucket_name).cloned().unwrap_or_default().match_(args.event_name, &args.object.name);
        drop(_g);

        if target_id_set.is_empty() {
            return;
        }

        // If S3LITE_API_SYNC_EVENTS is set, send events synchronously.
        self.target_list.deliver_entry(args.to_event(self.app, true), target_id_set, self.host.api.snapshot().is_sync_events_enabled());
    }

}

// NewEventNotifier - creates new event notification object.
pub fn new_event_notifier(ctx: &Ctx, app: &'static AppState) -> EventNotifier {
    // targetList/bucketRulesMap/bucketRemoteTargetRulesMap are populated by the notification system when it initialises the bucket targets
    EventNotifier { host: app.host_ports(), 
        rw_mutex: RWMutex::new(()),
        target_list: event::new_target_list(ctx),
        bucket_rules_map: RWMutex::new(HashMap::new()),
        app,
    }
}

s3lite_service_core::impl_hub_any!(EventNotifier);
