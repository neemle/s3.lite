// What wires an `ObjectLayerDeps` to the running server: the engine host over the process state, the deps of a state, the parts a
// built object layer hands to the composition code.
use crate::internal::grid;
use s3lite_metacache::DefaultMetacacheHost;
use std::time::Duration;
use super::*;
use crate::cmd::available_memory;
use crate::internal::bpool;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_erasure::env::{DefaultEngineHost, EngineHost};
use s3lite_rpc_client::{DefaultRpcClientHost, RpcClientHost};
use s3lite_xl_storage::host::{DefaultXlStorageHost, XlStorageHost};
use s3lite_types::reloc::misc::BLOCK_SIZE_V2;

/// Methods of `ObjectLayerDeps` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ObjectLayerDepsObjectLayerWiring1 {
    /// The dependencies of the running server: the handles of the given state, with the shard buffer pool sized
    /// for this node (the coders of the object layer take it with `Erasure::with_pool`).
    fn from_state(app: &'static AppState) -> Arc<Self>;
}

impl ObjectLayerDepsObjectLayerWiring1 for ObjectLayerDeps {
    /// The dependencies of the running server: the handles of the given state, with the shard buffer pool sized
    /// for this node (the coders of the object layer take it with `Erasure::with_pool`).
    fn from_state(app: &'static AppState) -> Arc<Self> {
        let byte_pool = shard_buffer_pool_for(&app.rt);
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
            rt: &app.rt, cfg: &app.cfg, api_config: app.cfg.api_config.view(), clock: Arc::new(s3lite_ports::hubs::runtime::SystemClock), rng: Arc::new(ThreadRng), tele: &app.tele, life: &app.life, infra: &app.infra,
            buckets: &app.buckets, ilm: &app.ilm, notify: &app.notify, tiers: &app.tiers, repl: &app.repl,
            sys: app.rt.sys_dirs(),
            app,
        })
    }
}

/// The engine host of the running server: reads the live drive config and calls the storage adapters and the heal
/// service (the engine cannot link them).
pub struct RootEngineHost {
    app: &'static AppState,
    rpc: Arc<dyn RpcClientHost>,
    xl: Arc<dyn XlStorageHost>,
}

impl RootEngineHost {
    /// The host over a process state.
    pub fn of(app: &'static AppState) -> Self {
        Self { app, rpc: Arc::new(RootRpcClientHost::new(app)), xl: Arc::new(RootXlStorageHost::of(app)) }
    }


}

#[async_trait::async_trait]
impl EngineHost for RootEngineHost {
    fn drive_max_timeout(&self) -> Duration {
        self.app.cfg.drive_config.read().get_max_timeout()
    }

    fn sys_dirs(&self) -> SysDirs {
        self.app.rt.sys_dirs()
    }

    fn rename_all(&self, source: &str, destination: &str, base_dir: &str) -> Result<()> {
        rename_all(&*self.xl, source, destination, base_dir)
    }

    async fn save_healing_tracker(&self, ctx: &Ctx, tracker: &mut HealingTracker) -> Result<()> {
        tracker.save(self.app, ctx).await
    }

    fn new_storage_api(&self, endpoint: Endpoint, options: StorageOpts) -> Result<Arc<dyn StorageAPI>> {
        new_storage_api_impl(endpoint, options, StorageHosts { rpc: self.rpc.clone(), xl: self.xl.clone(), grid: &self.app.infra.grid, sys: self.app.rt.sys_dirs() })
    }
}

/// What `newErasureServerPools` produces, for the composition code to publish.
pub struct ObjectLayerParts {
    /// The object layer.
    pub objects: Arc<ErasureServerPools>,
    /// The cluster-wide leader lock (`leader.lock`), which runs on `objects`.
    pub leader_lock: Arc<SharedLock>,
}

impl ObjectLayerParts {
    /// Publishes the parts in the process state: the leader lock first, then the object layer (so that a reader that
    /// sees the object layer finds the leader lock), and returns the object layer.
    pub fn install(self, app: &'static AppState) -> Arc<dyn ObjectLayer> {
        install_heal(app);
        *app.infra.leader_lock.write() = Some(self.leader_lock);
        let pools: Arc<dyn PoolsHandle> = self.objects.clone();
        *app.infra.pools.write() = Some(pools);
        *app.infra.xl_host.write() = Some(Arc::new(RootXlStorageHost::of(app)));
        let objects: Arc<dyn ObjectLayer> = self.objects;
        *app.infra.objects.write() = Some(objects.clone());
        objects
    }
}

/// The shard buffer pool sized for the node described by `rt` (distributed mode, CI flag, available memory).
fn shard_buffer_pool_for(runtime: &RuntimeState) -> Arc<bpool::BytePoolCap> {
    let n = shard_buffer_count(
        runtime.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst),
        runtime.is_cicd.load(std::sync::atomic::Ordering::SeqCst),
        available_memory(),
    );
    new_shard_buffer_pool(n)
}
