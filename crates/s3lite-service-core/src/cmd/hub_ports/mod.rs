//! Narrow ports of the hubs whose types live in this crate (what the hub offers its consumers), one file per hub.
#![warn(unused_must_use)]

mod notification;
pub use notification::*;
mod notification_types;
pub use notification_types::*;
