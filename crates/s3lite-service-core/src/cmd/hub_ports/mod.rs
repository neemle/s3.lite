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

/// `impl_hub_any!(Type, ...)` provides the two methods for the concrete hub types (an explicit impl per hub, not a blanket one: a
/// blanket impl would also apply to the handles and wrappers and answer with the wrong object).
#[macro_export]
macro_rules! impl_hub_any {
    ($($t:ty),+ $(,)?) => {
        $(impl $crate::cmd::HubAny for $t {
            fn hub_as_any(&self) -> &dyn std::any::Any {
                self
            }
            fn hub_into_any_arc(self: std::sync::Arc<Self>) -> std::sync::Arc<dyn std::any::Any + Send + Sync> {
                self
            }
        })+
    };
}

impl_hub_any!(NoPeers, DisabledSiteReplication);
mod api_config;
pub use api_config::*;
mod api_config_impl;
mod runtime;
pub use runtime::*;
mod bucket_targets;
pub use bucket_targets::*;
mod replication_stats;
pub use replication_stats::*;
mod replication_pool;
pub use replication_pool::*;
mod pools;
pub use pools::*;
