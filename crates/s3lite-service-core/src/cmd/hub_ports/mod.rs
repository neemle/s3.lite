//! Narrow ports of the hubs whose types live in this crate (what the hub offers its consumers), one file per hub.
#![warn(unused_must_use)]

mod request_auth;
pub use request_auth::*;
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

pub use s3lite_host_ports::{HubAny, HubSlot};

crate::impl_hub_any!(NoPeers, DisabledSiteReplication);

mod api_config_impl;
mod runtime;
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
mod tier;
pub use tier::*;
mod event_notifier;
pub use event_notifier::*;
mod host;
pub use host::*;
mod host_access;

#[cfg(test)]
mod notification_no_peers_tests;
#[cfg(test)]
mod site_replication_disabled_tests;
