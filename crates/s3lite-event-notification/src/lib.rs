//! s3lite-event-notification: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

pub mod event_notification;
pub use event_notification::*;
pub mod notification_summary;
pub use notification_summary::*;
