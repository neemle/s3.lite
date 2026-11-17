//! AppState context `notify`: Notification system, event notifier, target lists, listen bus.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use crate::internal::config::lambda::event as levent;
use crate::internal::event;
use crate::internal::pubsub;

s3lite_state::state_struct! {
    /// Notification system, event notifier, target lists, listen bus.
    pub struct NotifyState {
        /// Was `static globalEventNotifier`.
        pub event_notifier: Svc<EventNotifier> = Svc::new();
        /// global Listen system to send S3 API events to registered listeners
        /// Was `static globalHTTPListen`.
        pub http_listen: LazyLock<Arc<pubsub::PubSub<event::Event, pubsub::Mask>>> = LazyLock::new(|| pubsub::New::<event::Event, pubsub::Mask>(0));
        /// Was `static globalLambdaTargetList`.
        pub lambda_target_list: Svc<levent::TargetList> = Svc::new();
        /// Was `static globalNotificationSys`.
        pub notification_sys: Svc<NotificationSys> = Svc::new();
        /// Was `static globalNotifyTargetList`.
        pub notify_target_list: Svc<event::TargetList> = Svc::new();
    }
}
