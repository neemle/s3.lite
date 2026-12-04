use super::*;
use crate::prelude::*;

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

#[cfg(test)]
mod object_layer_parts_tests;
