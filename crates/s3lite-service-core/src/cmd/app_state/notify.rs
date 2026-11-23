//! Process-state context `notify`: Notification system, event notifier, target lists.
#![warn(unused_must_use)]
use crate::cmd::hub_ports::{EventNotifierHandle, NotificationHandle};
use s3lite_state::Svc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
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
