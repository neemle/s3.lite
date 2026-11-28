//! PORT OF go-src/cmd/notification.go (1632 lines)

#![warn(unused_must_use)]

mod notification_sys;
mod notification_sys_load_delete;
mod notification_sys_get;
mod notification_sys_storage_server;
mod notification_sys_get_log;
mod notification_deps;
mod notification_group;
mod peer_notification;
mod peer_call;

pub use notification_sys::NotificationSys;
pub use notification_deps::NotificationDeps;
pub(crate) use peer_notification::{close_when_done, forward_channel};
pub use peer_notification::{new_notification_handle, new_notification_sys, notification_system};


s3lite_service_core::impl_hub_any!(NotificationSys);

#[cfg(test)]
mod tests;
#[cfg(test)]
mod peer_reports_tests;
#[cfg(test)]
mod peer_rest_reports_tests;
