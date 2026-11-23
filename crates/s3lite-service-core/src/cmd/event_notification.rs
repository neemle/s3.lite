//! PORT OF go-src/cmd/event-notification.go (260 lines)
#![warn(unused_must_use)]
use crate::cmd::AppState;
use crate::cmd::HostPorts;
use crate::cmd::EventNotifier;
use std::collections::HashMap;
use s3lite_ctx::Ctx;
use crate::internal::event;
use parking_lot::RwLock as RWMutex;


// NewEventNotifier - creates new event notification object.
pub fn new_event_notifier(ctx: &Ctx, app: &'static AppState) -> EventNotifier {
    // targetList/bucketRulesMap/bucketRemoteTargetRulesMap are populated by the notification system when it initialises the bucket targets
    EventNotifier { host: HostPorts::of(app), 
        rw_mutex: RWMutex::new(()),
        target_list: event::new_target_list(ctx),
        bucket_rules_map: RWMutex::new(HashMap::new()),
        app,
    }
}





