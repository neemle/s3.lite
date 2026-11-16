//! `ObjectLayerDeps`: what the erasure object layer is built from, and `ObjectLayerParts`: what building it produces.
//!
//! The Go constructor `newErasureServerPools` published its result itself: it set the process object layer, the leader
//! lock, the shard buffer pool and the local drive map, so the order of those writes was part of the boot sequence and
//! nothing could build a second, independent object layer. Here the constructor reads its shared handles from an
//! explicit [`ObjectLayerDeps`] and hands back an [`ObjectLayerParts`]; the composition code ([`ObjectLayerParts::install`])
//! is the only place that publishes them.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::internal::bpool;
use super::object_api_common::blockSizeV2;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_erasure::env::{DefaultEngineHost, EngineHost};
use s3lite_rpc_client::{DefaultRpcClientHost, RpcClientHost};
use std::time::Duration;

/// The shared handles of one object layer. Cloning shares them (every field is an `Arc`).
#[derive(Clone)]
pub struct ObjectLayerDeps {
    /// The drives local to this node (`globalLocalDrivesMap` and friends).
    pub drives: Arc<LocalDrives>,
    /// Lock acquisition timeout of the namespace locks of object operations (`globalOperationTimeout`).
    pub operation_timeout: Arc<dynamicTimeout>,
    /// Lock acquisition timeout of delete operations (`globalDeleteOperationTimeout`).
    pub delete_operation_timeout: Arc<dynamicTimeout>,
    /// Lock acquisition timeout of the listing recovery (`globalListingOperationTimeout`).
    pub listing_operation_timeout: Arc<dynamicTimeout>,
    /// The shard buffer pool (`globalBytePoolCap`).
    pub byte_pool: Arc<bpool::BytePoolCap>,
    /// What the erasure engine needs from its host: the drive timeout, the drive factory, the renamer and the healing
    /// tracker store (`s3lite_erasure::env::EngineHost`).
    pub engine: Arc<dyn EngineHost>,
    /// What the inter-node clients (remote drives, lock clients) need from their host (`RpcClientHost`).
    pub rpc: Arc<dyn RpcClientHost>,
}

/// The engine host of the running server: reads the live drive config and calls the storage adapters and the heal
/// service (the engine cannot link them).
pub struct RootEngineHost {
    rpc: Arc<dyn RpcClientHost>,
}

impl RootEngineHost {
    pub fn new() -> Self {
        Self { rpc: rootRpcHost() }
    }
}

#[async_trait::async_trait]
impl EngineHost for RootEngineHost {
    fn drive_max_timeout(&self) -> Duration {
        app().cfg.drive_config.read().GetMaxTimeout()
    }

    fn rename_all(&self, src: &str, dst: &str, base_dir: &str) -> Result<()> {
        renameAll(src, dst, base_dir)
    }

    async fn save_healing_tracker(&self, ctx: &Ctx, tracker: &mut healingTracker) -> Result<()> {
        tracker.save(ctx).await
    }

    fn new_storage_api(&self, endpoint: Endpoint, opts: storageOpts) -> Result<Arc<dyn StorageAPI>> {
        newStorageAPIImpl(endpoint, opts, self.rpc.clone())
    }
}

/// The default of `globalOperationTimeout`.
pub fn newOperationTimeout() -> Arc<dynamicTimeout> {
    newDynamicTimeout(Duration::from_secs(10 * 60), Duration::from_secs(5 * 60))
}

/// The default of `globalDeleteOperationTimeout`.
pub fn newDeleteOperationTimeout() -> Arc<dynamicTimeout> {
    newDynamicTimeout(Duration::from_secs(5 * 60), Duration::from_secs(60))
}

/// The default of `globalListingOperationTimeout`: its own failure history and a five-second caller budget.
pub fn newListingOperationTimeout() -> Arc<dynamicTimeout> {
    newDynamicTimeout(Duration::from_secs(5), Duration::from_secs(5))
}

/// The number of shard buffers a node keeps: single node 1024, distributed 2048, at most a quarter of the memory
/// (half a block per buffer pair), 256 on CI and 32 bit platforms.
pub fn shardBufferCount(dist: bool, cicd: bool, available_memory: u64) -> u64 {
    let n = if dist { 2048u64 } else { 1024u64 };
    let n = n.min(available_memory / (blockSizeV2 as u64 * 2));
    if cicd || usize::BITS == 32 { 256 } else { n }
}

/// Builds the shard buffer pool of `n` buffers (pre-populated from 16384 buffers, which is 32 GiB of 2 MiB blocks).
pub fn newShardBufferPool(n: u64) -> Arc<bpool::BytePoolCap> {
    let pool = bpool::NewBytePoolCap(n, blockSizeV2 as isize, blockSizeV2 as isize * 2);
    if n >= 16384 {
        pool.Populate();
    }
    Arc::new(pool)
}

impl ObjectLayerDeps {
    /// The dependencies of the running server: the handles of the process state, with the shard buffer pool sized
    /// for this node and published as `globalBytePoolCap` (the erasure crate still reads it through that static).
    pub fn from_app() -> Arc<Self> {
        let rt = &app().rt;
        let n = shardBufferCount(
            rt.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst),
            rt.is_cicd.load(std::sync::atomic::Ordering::SeqCst),
            availableMemory(),
        );
        let byte_pool = newShardBufferPool(n);
        globalBytePoolCap.Store(byte_pool.clone());
        Arc::new(Self {
            drives: app().infra.drives.clone(),
            operation_timeout: app().infra.operation_timeout.clone(),
            delete_operation_timeout: app().infra.delete_operation_timeout.clone(),
            listing_operation_timeout: app().infra.listing_operation_timeout.clone(),
            byte_pool,
            engine: Arc::new(RootEngineHost::new()),
            rpc: rootRpcHost(),
        })
    }

    /// Independent dependencies that share nothing with the process state: own drive registry, own timeouts and a
    /// small pool. It does not touch `globalBytePoolCap`.
    pub fn standalone() -> Arc<Self> {
        Arc::new(Self {
            drives: Arc::new(LocalDrives::new()),
            operation_timeout: newOperationTimeout(),
            delete_operation_timeout: newDeleteOperationTimeout(),
            listing_operation_timeout: newListingOperationTimeout(),
            byte_pool: newShardBufferPool(256),
            engine: Arc::new(DefaultEngineHost),
            rpc: Arc::new(DefaultRpcClientHost),
        })
    }
}

/// What `newErasureServerPools` produces, for the composition code to publish.
pub struct ObjectLayerParts {
    /// The object layer.
    pub objects: Arc<erasureServerPools>,
    /// The cluster-wide leader lock (`leader.lock`), which runs on `objects`.
    pub leader_lock: Arc<sharedLock>,
}

impl ObjectLayerParts {
    /// Publishes the parts in the process state: the leader lock first, then the object layer (so that a reader that
    /// sees the object layer finds the leader lock), and returns the object layer.
    pub fn install(self) -> Arc<dyn ObjectLayer> {
        *app().infra.leader_lock.write() = Some(self.leader_lock);
        let objects: Arc<dyn ObjectLayer> = self.objects;
        setObjectLayer(Some(objects.clone()));
        objects
    }
}
