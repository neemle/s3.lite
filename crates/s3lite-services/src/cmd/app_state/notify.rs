//! AppState context `notify`: Notification system, event notifier, target lists.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use crate::internal::config::lambda::event as levent;
use crate::internal::event;
use crate::internal::pubsub;

s3lite_state::state_struct! {
    /// Notification system, event notifier, target lists.
    pub struct NotifyState {
        /// Was `static globalEventNotifier`.
        pub event_notifier: Svc<EventNotifier> = Svc::new();
        /// Was `static globalLambdaTargetList`.
        pub lambda_target_list: Svc<levent::TargetList> = Svc::new();
        /// Was `static globalNotificationSys`.
        pub notification_sys: Svc<NotificationSys> = Svc::new();
        /// Was `static globalNotifyTargetList`.
        pub notify_target_list: Svc<event::TargetList> = Svc::new();
    }
}
