// What wires an `ObjectLayerDeps` to the running server: the engine host over the process state, the deps of a state, the parts a
// built object layer hands to the composition code.
use std::time::Duration;
use anyhow::Result;
use async_trait::async_trait;
use crate::lowered::{HealingTrackerPersist, metacache_of};
use crate::xl_storage_host::RootXlStorageHost;
use s3lite_erasure::env::StorageOpts;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_metacache::host::MetacacheHost;
use s3lite_objects::object_layer_deps::{ObjectLayerDeps, new_shard_buffer_pool, shard_buffer_count};
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{
    AppState, BucketMetadataStore, RootRpcClientHost, StorageHosts, host, new_storage_api_impl,
    runtime,
};
use s3lite_service_core::cmd::hub_ports::{HostPorts, ThreadRng, TierConfigEditing};
use s3lite_types::cmd::{byte_pool, endpoint};
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_xl_storage::cmd::rename_all;
use std::sync::Arc;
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
use crate::cmd::available_memory;
use crate::internal::bpool;
use s3lite_ctx::Ctx;
use s3lite_erasure::env::EngineHost;
use s3lite_rpc_client::RpcClientHost;
use s3lite_xl_storage::host::XlStorageHost;

/// Methods of `ObjectLayerDeps` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ObjectLayerDepsFromState {
    /// The dependencies of the running server: the handles of the given state, with the shard buffer pool sized
    /// for this node (the coders of the object layer take it with `Erasure::with_pool`).
    fn from_state(app: &'static AppState) -> Arc<Self>;
}

impl ObjectLayerDepsFromState for ObjectLayerDeps {
    /// The dependencies of the running server: the handles of the given state, with the shard buffer pool sized
    /// for this node (the coders of the object layer take it with `Erasure::with_pool`).
    fn from_state(app: &'static AppState) -> Arc<Self> {
        let host = app.host_ports();
        let byte_pool = shard_buffer_pool_for(app.host_ports());
        Arc::new(Self {
            drives: app.infra.drives.clone(),
            operation_timeout: app.infra.operation_timeout.clone(),
            delete_operation_timeout: app.infra.delete_operation_timeout.clone(),
            listing_operation_timeout: app.infra.listing_operation_timeout.clone(),
            byte_pool,
            engine: Arc::new(RootEngineHost::of(app)),
            rpc: Arc::new(RootRpcClientHost::new(app)),
            heal: &app.heal,
            scanner: &app.scanner,
            lock_server: &app.infra.lock_server,
            grid: &app.infra.grid,
            shared_lock_timeout: app.infra.shared_lock_timeout.clone(),
            xl: Arc::new(RootXlStorageHost::of(app)),
            metacache: metacache_of(app),
            host: app.host_ports(), node: app.host_ports().node, deployment: &app.cells.rt, storage_class: app.host_ports().storage_class.clone(), drive_config: app.host_ports().drive_config.clone(), api_config: app.host_ports().api.clone(), clock: Arc::new(s3lite_ports::hubs::runtime::SystemClock), rng: Arc::new(ThreadRng), tele: &app.tele, life: &app.life, infra: &app.infra,
            buckets: &app.buckets, ilm: &app.ilm, notify: &app.notify, tiers: &app.tiers, repl: &app.repl,
            sys: host.node.sys_dirs(),
            app,
        })
    }
}

/// The engine host of the running server: reads the live drive config and calls the storage adapters and the heal
/// service (the engine cannot link them).
pub struct RootEngineHost {
    app: &'static AppState,

    host: HostPorts<'static>,
    rpc: Arc<dyn RpcClientHost>,
    xl: Arc<dyn XlStorageHost>,
}

impl RootEngineHost {
    /// The host over a process state.
    pub fn of(app: &'static AppState) -> Self {
        Self { app, host: app.host_ports(), rpc: Arc::new(RootRpcClientHost::new(app)), xl: Arc::new(RootXlStorageHost::of(app)) }
    }


}

#[async_trait::async_trait]
impl EngineHost for RootEngineHost {
    fn drive_max_timeout(&self) -> Duration {
        self.host.drive_config.snapshot().get_max_timeout()
    }

    fn sys_dirs(&self) -> SysDirs {
        self.host.node.sys_dirs()
    }

    fn rename_all(&self, source: &str, destination: &str, base_dir: &str) -> Result<()> {
        rename_all(&*self.xl, source, destination, base_dir)
    }

    async fn save_healing_tracker(&self, ctx: &Ctx, tracker: &mut HealingTracker) -> Result<()> {
        tracker.save(self.app, ctx).await
    }

    fn new_storage_api(&self, endpoint: Endpoint, options: StorageOpts) -> Result<Arc<dyn StorageAPI>> {
        new_storage_api_impl(endpoint, options, StorageHosts { rpc: self.rpc.clone(), xl: self.xl.clone(), grid: &self.app.infra.grid, sys: self.host.node.sys_dirs() })
    }
}

/// The shard buffer pool sized for the node described by `rt` (distributed mode, CI flag, available memory).
fn shard_buffer_pool_for(runtime: HostPorts<'_>) -> Arc<bpool::BytePoolCap> {
    let n = shard_buffer_count(
        runtime.node.is_dist_erasure(),
        runtime.node.is_cicd(),
        available_memory(),
    );
    new_shard_buffer_pool(n)
}
