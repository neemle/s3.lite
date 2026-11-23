//! Process-state context `notify`: Notification system, event notifier, target lists.
#![warn(unused_must_use)]
use super::super::*;
use crate::internal::event;

s3lite_state::state_struct! {
    /// Notification system, event notifier, target lists.
    pub struct NotifyState {
        /// Was `static globalEventNotifier`.
        pub event_notifier: Svc<dyn EventNotifierHandle> = Svc::new();
        /// Was `static globalNotificationSys`.
        pub notification_sys: Svc<dyn NotificationHandle> = Svc::new();
        /// Was `static globalNotifyTargetList`.
        pub notify_target_list: Svc<event::TargetList> = Svc::new();
    }
}
