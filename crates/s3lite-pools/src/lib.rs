//! s3lite-pools (rank R7): Object layer engine: erasure sets and server pools (placement, decommission, rebalance, consistency), objects, multipart and healing on top of the erasure crate, listing over the metacache
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use std::collections::HashMap;
use anyhow::anyhow;
use s3lite_types::cmd::{
    ChecksumInfo, DELETE_TYPE, InsufficientReadQuorum, LEGACY_TYPE, OBJECT_TYPE, ObjectInfo,
    TransitionedObject, XL_FLAG_FREE_VERSION, XL_META_VERSION, XlFlags, XlMetaV1Object,
    XlMetaV2DeleteMarker, XlMetaV2Object, XlMetaV2ShallowVersion, XlMetaV2Version,
    XlMetaV2VersionHeader, to_object_err,
};
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::reloc::erasure::HIGHWAY_HASH256_S;
use base64::Engine as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
pub use s3lite_service_core::cmd::*;
pub use s3lite_request_auth::{authorize_request_with, signed_header_names, validate_admin_signature_with};
#[cfg(test)]
use s3lite_service_core::cmd::{PoolObjInfo, cfg, tier};
#[cfg(test)]
use s3lite_service_core::cmd::Type as _;
#[cfg(test)]
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
#[cfg(test)]
use s3lite_service_core::prelude::ReaderPtr as _;
#[cfg(test)]
use s3lite_service_core::prelude::Store as _;
#[cfg(test)]
use s3lite_service_core::prelude::Type as _;
pub use s3lite_heal::*;
pub use s3lite_ilm::*;
pub use s3lite_scanner::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kms_go};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub use s3lite_objects::*;
pub use s3lite_multipart::*;
pub use s3lite_sets::*;
pub use s3lite_restore::*;
pub(crate) mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    pub use super::*;
}

pub mod erasure_purge_records;
pub use erasure_purge_records::*;
pub mod pool_admin_reads_topology;
pub use pool_admin_reads_topology::*;
pub mod erasure_server_pool;
pub use erasure_server_pool::*;
pub mod erasure_server_pool_consistency;
pub use erasure_server_pool_consistency::*;
pub mod erasure_server_pool_decom;
pub use erasure_server_pool_decom::*;
pub mod erasure_server_pool_lifecycle;
pub use erasure_server_pool_lifecycle::*;
pub mod erasure_server_pool_locks;
pub use erasure_server_pool_locks::*;
pub mod erasure_server_pool_migration;
pub use erasure_server_pool_migration::*;
pub mod erasure_server_pool_rebalance;
pub use erasure_server_pool_rebalance::*;
pub mod erasure_server_pool_tier_ownership;
pub use erasure_server_pool_tier_ownership::*;
pub mod restore_attempt;
pub use restore_attempt::*;

pub(crate) mod lowered;
pub mod pools_ports;
pub use pools_ports::*;
pub mod erasure_server_pool_decom_gen;
pub mod erasure_server_pool_rebalance_gen;
pub use erasure_server_pool_rebalance_gen::*;


pub mod prefix_usage;
pub use prefix_usage::*;
pub mod erasure_multipart_listing_pools;
pub mod erasure_version_purge_pools;
pub mod replica_content_pools;
pub mod restore_generation_pools;
pub mod object_layer_parts;
pub use object_layer_parts::*;
pub mod restore_stage_pools;
pub mod pool_admin_types;
pub use pool_admin_types::*;
pub mod pool_admin_reads;
