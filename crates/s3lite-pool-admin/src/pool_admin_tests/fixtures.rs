use crate::{
    ErasureObjects, ErasureServerPools, ErasureSets, FormatErasureV3, ObjectLayerDeps, PoolAdministration, PoolMeta,
    new_ns_lock, new_pool_meta, new_s3_peer_sys,
};
use s3lite_ilm::IlmSlots;
use s3lite_ports::ports::storage::{StorageAPI, StoragePath};
use s3lite_types::cmd::{EndpointServerPools, Endpoints, PoolEndpoints, new_endpoint};
use std::sync::{Arc, atomic::Ordering};

mod fixtures_listings;
mod fixtures_moving;
mod fixtures_pools;
pub(crate) use fixtures_listings::*;
pub(crate) use fixtures_moving::*;
pub(crate) use fixtures_pools::*;

#[path = "drive.rs"]
pub(crate) mod drive;
