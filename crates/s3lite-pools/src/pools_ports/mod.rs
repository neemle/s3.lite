//! The forwarding implementations of the narrow ports of the pool layer (declared in the core, `cmd::hub_ports`) on
//! `ErasureServerPools`, and the typed accessor the crate's own code and the tests use to reach the concrete type behind
//! `app.infra.pools`.
#![warn(unused_must_use)]
use crate::erasure_server_pool::ErasureServerPools;
use s3lite_batch::batch_policy_port::BatchPolicySnapshotHandle;
use s3lite_ilm::ExpiryOp;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{infra, pools};
use s3lite_service_core::cmd::hub_ports::{HubAny, PoolAdministrationHandle};
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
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
