//! The forwarding implementations of the narrow ports of the pool layer (declared in the core, `cmd::hub_ports`) on
//! `ErasureServerPools`, and the typed accessor the crate's own code and the tests use to reach the concrete type behind
//! `app.infra.pools`.
#![warn(unused_must_use)]
use crate::erasure_server_pool::ErasureServerPools;
use s3lite_batch::batch_policy_port::BatchPolicySnapshotHandle;
use s3lite_ilm::ExpiryOp;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::infra;
use s3lite_service_core::cmd::hub_ports::{HubAny, PoolAdministrationHandle};
use s3lite_erasure::prelude::Engine as _;
use s3lite_etcd::cmd::Engine as _;
use s3lite_metacache::prelude::Engine as _;
use s3lite_ports::prelude::Engine as _;
use s3lite_service_core::prelude::Engine as _;
use s3lite_types::prelude::Engine as _;
use s3lite_xl_storage::prelude::Engine as _;
use std::sync::Arc;

mod pools_impl;
mod pools_maintenance_impl;
mod batch_rotate_impl;

s3lite_service_core::impl_hub_any!(ErasureServerPools);

/// The concrete pool layer of a process state.
pub fn concrete_server_pools(infra: &InfraState) -> Option<Arc<ErasureServerPools>> {
    infra.pools.clone().and_then(|handle| handle.hub_into_any_arc().downcast::<ErasureServerPools>().ok())
}

/// The pool administration of an object layer, when it is the pooled one (the typed answer to Go's `.(*erasureServerPools)`).
pub fn pool_administration(object_layer: &dyn ObjectLayer) -> Option<&dyn PoolAdministrationHandle> {
    object_layer.as_any().downcast_ref::<ErasureServerPools>().map(|pools| pools as &dyn PoolAdministrationHandle)
}
