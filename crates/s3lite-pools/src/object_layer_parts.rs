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
