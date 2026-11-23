//! The forwarding implementations of the narrow ports declared in the core (`s3lite_service_core::cmd::hub_ports`) on the
//! replication types, and the typed accessors the crate's own code and the inbound adapters use to reach the concrete
//! types behind the process-state slots.
#![warn(unused_must_use)]
use crate::bucket_replication::ReplicationPool;
use crate::Engine as _;
use s3lite_erasure::prelude::Engine as _;
use s3lite_etcd::cmd::Engine as _;
use s3lite_ports::prelude::Engine as _;
use s3lite_service_core::prelude::Engine as _;
use s3lite_types::prelude::Engine as _;
use s3lite_xl_storage::prelude::Engine as _;

mod replication_pool_impl;
mod slots;
pub use slots::*;

s3lite_service_core::impl_hub_any!(ReplicationPool);
