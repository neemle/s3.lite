//! Narrow ports of the hubs whose types live in this crate (what the hub offers its consumers), one file per hub.
#![warn(unused_must_use)]
use std::sync::Arc;

mod request_auth;
pub use request_auth::*;
mod bucket_meta;
pub use bucket_meta::*;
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

/// A process-state slot that holds a service whose concrete type lives in a crate above the core: the core only keeps the
/// object (installed by the composition root), the crate that owns the type reads it back through its slot extension trait.
pub trait HubSlot {
    /// The concrete service (panics like an empty slot when it was not installed or holds another type).
    fn concrete<T: Send + Sync + 'static>(&self) -> Arc<T>;
    /// The concrete service, when it was installed.
    fn concrete_now<T: Send + Sync + 'static>(&self) -> Option<Arc<T>>;
    /// Installs the service.
    fn install_concrete<T: HubAny + Send + Sync + 'static>(&self, value: Arc<T>);
}

impl HubSlot for s3lite_state::Svc<dyn HubAny> {
    fn concrete<T: Send + Sync + 'static>(&self) -> Arc<T> {
        self.concrete_now::<T>().unwrap_or_else(|| panic!("the slot for {} is not installed", std::any::type_name::<T>()))
    }
    fn concrete_now<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.as_ref().and_then(|handle| handle.hub_into_any_arc().downcast::<T>().ok())
    }
    fn install_concrete<T: HubAny + Send + Sync + 'static>(&self, value: Arc<T>) {
        self.svc_set(Some(value as Arc<dyn HubAny>));
    }
}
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
mod ilm;
pub use ilm::*;
mod host;
pub use host::*;
mod host_access;
pub use host_access::*;
