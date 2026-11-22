//! PORT OF go-src/cmd/event-notification.go (260 lines)
#![warn(unused_must_use)]
use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::EventNotifier;
use std::collections::HashMap;
use s3lite_ctx::Ctx;
use s3lite_crypto::internal::crypto;
use s3lite_service_core::internal::event;
use s3lite_service_core::internal::http as xhttp;
use s3lite_policy::domain::policy;
use parking_lot::RwLock as RWMutex;


// NewEventNotifier - creates new event notification object.
pub fn new_event_notifier(ctx: &Ctx, app: &'static AppState) -> EventNotifier {
    // targetList/bucketRulesMap/bucketRemoteTargetRulesMap are populated by NotificationSys.InitBucketTargets()
    EventNotifier {
        rw_mutex: RWMutex::new(()),
        target_list: event::new_target_list(ctx),
        bucket_rules_map: RWMutex::new(HashMap::new()),
        app,
    }
}





