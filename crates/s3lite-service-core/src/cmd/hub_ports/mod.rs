//! Narrow ports of the hubs whose types live in this crate (what the hub offers its consumers), one file per hub.
#![warn(unused_must_use)]
use std::sync::Arc;

mod notification;
pub use notification::*;
mod notification_types;
pub use notification_types::*;
mod site_replication;
pub use site_replication::*;
mod site_replication_disabled;
pub use site_replication_disabled::*;
mod notification_no_peers;
pub use notification_no_peers::*;

/// Test beds reach the concrete hub behind a handle through this (production code never does).
pub trait HubAny: Send + Sync {
    fn hub_as_any(&self) -> &dyn std::any::Any;
    fn hub_into_any_arc(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync>;
}

impl<T: std::any::Any + Send + Sync> HubAny for T {
    fn hub_as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn hub_into_any_arc(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> {
        self
    }
}
