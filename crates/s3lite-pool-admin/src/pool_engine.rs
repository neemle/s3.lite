//! The administration of the pools as the engine the pool layer calls: the decommission, the rebalance and the background heal of fresh
//! drives run here, the pool layer holds this engine behind the narrow ports (`PoolEngine`) and `new_erasure_server_pools` builds both.
#![warn(unused_must_use)]
use anyhow::Result;
use async_trait::async_trait;
use crate::erasure_server_pool_delete_all::ErasureServerPoolsErasureServerPoolDeleteAll2;
use crate::lowered::init_auto_heal;
use crate::pool_decommission::{
    ErasureServerPoolsPoolDecommission1, ErasureServerPoolsPoolDecommission4,
    ErasureServerPoolsPoolDecommission5,
};
use crate::pool_rebalance::{
    ErasureServerPoolsPoolRebalance1, ErasureServerPoolsPoolRebalance3,
    ErasureServerPoolsPoolRebalance4,
};
use s3lite_metacache::cmd::{MetaCacheEntriesSorted, MetaCacheEntry};
use s3lite_metacache::cmd::metacache_set::ListPathOptions;
use s3lite_objects::object_layer_deps::ObjectLayerDeps;
use s3lite_pool_listing::metacache_server_pool::ErasureServerPoolsMetacacheServerPool1;
use s3lite_pools::erasure_server_pool::{ErasureServerPools, assemble_server_pools};
use s3lite_pools::object_layer_parts::ObjectLayerParts;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_service_core::cmd::{buckets, pools};
use s3lite_service_core::cmd::hub_ports::{
    PoolBackground, PoolDecommissionControl, PoolDeleteAllVersions, PoolListing,
    PoolRebalanceControl, PoolRebalanceRunner, PoolTopologyBroadcast,
};
use s3lite_service_core::cmd::pools_types::{PoolStatus, RebalSaveOpts};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::cmd::endpoint::EndpointServerPools;
use s3lite_types::prelude::Error;
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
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
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::sync::{Arc, Weak};

/// Builds the server pools over the given endpoints, installs their administration and starts them.
pub async fn new_erasure_server_pools(ctx: &Ctx, endpoint_server_pools: EndpointServerPools, deps: Arc<ObjectLayerDeps>) -> Result<ObjectLayerParts> {
    let pools = assemble_server_pools(ctx, endpoint_server_pools, deps.clone()).await?;
    pools.install_engine(Arc::new(PoolAdministration::new(&pools)));
    let leader_lock = pools.start(ctx, &deps).await;
    Ok(ObjectLayerParts { objects: pools, leader_lock })
}

/// What the pool layer asks of its administration (the pool layer holds it behind `PoolEngine`; the pools own it, it only watches them).
pub struct PoolAdministration {
    pools: Weak<ErasureServerPools>,
}

impl PoolAdministration {
    pub fn new(pools: &Arc<ErasureServerPools>) -> Self {
        Self { pools: Arc::downgrade(pools) }
    }

    fn pools(&self) -> Arc<ErasureServerPools> {
        self.pools.upgrade().expect("the pools outlive their administration")
    }
}

#[async_trait::async_trait]
impl PoolBackground for PoolAdministration {
    async fn start_auto_heal(&self) {
        init_auto_heal(&GLOBAL_CONTEXT, self.pools()).await;
    }

    async fn restart_decommission(&self, ctx: &Ctx, pool_index: usize) {
        self.pools().do_decommission_in_routine(ctx, pool_index).await;
    }
}

#[async_trait::async_trait]
impl PoolDeleteAllVersions for PoolAdministration {
    async fn delete_all_versions(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.pools().delete_all_versions(ctx, bucket, object, options).await
    }
}

#[async_trait::async_trait]
impl PoolListing for PoolAdministration {
    async fn list_path(&self, ctx: &Ctx, options: &mut ListPathOptions) -> (MetaCacheEntriesSorted, Option<Error>) {
        self.pools().list_path(ctx, options).await
    }
    async fn resolve_listing_group(&self, ctx: &Ctx, bucket: &str, group: Vec<MetaCacheEntry>) -> Result<Option<MetaCacheEntry>> {
        self.pools().resolve_listing_group(ctx, bucket, group).await
    }
}

#[async_trait::async_trait]
impl PoolDecommissionControl for PoolAdministration {
    async fn decommission(&self, ctx: &Ctx, indices: &[i32]) -> Result<()> {
        self.pools().decommission_pools(ctx, indices).await
    }
    async fn decommission_cancel(&self, ctx: &Ctx, index: i32) -> Result<()> {
        self.pools().cancel_decommission(ctx, index).await
    }
    fn is_decommission_running(&self) -> bool {
        self.pools().decommission_is_running()
    }
    async fn status(&self, ctx: &Ctx, index: i32) -> Result<PoolStatus> {
        self.pools().decommission_status(ctx, index).await
    }
    async fn reload_pool_meta(&self, ctx: &Ctx) -> Result<()> {
        self.pools().reload_decommission_meta(ctx).await
    }
}

#[async_trait::async_trait]
impl PoolRebalanceControl for PoolAdministration {
    async fn init_rebalance_meta(&self, ctx: &Ctx, buckets: &[String]) -> Result<String> {
        self.pools().init_rebalance_meta(ctx, buckets).await
    }
    async fn is_rebalance_started(&self, ctx: &Ctx) -> bool {
        self.pools().rebalance_is_started(ctx).await
    }
    fn stop_rebalance(&self) -> Result<()> {
        self.pools().stop_rebalancing()
    }
    async fn save_rebalance_stats(&self, ctx: &Ctx, pool_idx: usize, options: RebalSaveOpts) -> Result<()> {
        self.pools().persist_rebalance_stats(ctx, pool_idx, options).await
    }
    async fn load_rebalance_meta(&self, ctx: &Ctx) -> Result<()> {
        self.pools().load_rebalance_meta(ctx).await
    }
}

impl PoolRebalanceRunner for PoolAdministration {
    fn start_rebalance(&self) {
        self.pools().start_rebalancing();
    }
}
