//! Typed access to the concrete replication types behind the three slots of the process state (`app.repl`): the slots hold
//! the narrow-port handles so that the core never names the concrete types; this crate's code and the inbound adapters that
//! need the concrete object ask here.
#![warn(unused_must_use)]
use super::super::*;
use std::sync::Arc;

/// The concrete replication types of a process state.
pub trait ReplicationSlots {
    /// The bucket target registry (panics like any empty slot when it was not installed).
    fn targets(&self) -> Arc<BucketTargetSys>;
    /// The replication statistics, when the replication background was started.
    fn stats_now(&self) -> Option<Arc<ReplicationStats>>;
    /// The replication pool, when the replication background was started.
    fn pool_now(&self) -> Option<Arc<ReplicationPool>>;
    /// The replication pool once the boot sets it.
    fn pool(&self) -> impl std::future::Future<Output = Option<Arc<ReplicationPool>>> + Send;
}

fn concrete<T: Send + Sync + 'static>(handle: Arc<dyn HubAny>) -> Arc<T> {
    handle.hub_into_any_arc().downcast::<T>().unwrap_or_else(|_| panic!("the replication slot holds {}", std::any::type_name::<T>()))
}

impl ReplicationSlots for ReplState {
    fn targets(&self) -> Arc<BucketTargetSys> {
        let handle: Arc<dyn BucketTargetsHandle> = self.bucket_target_sys.svc_arc().expect("the bucket target registry is installed");
        concrete::<BucketTargetSys>(handle)
    }
    fn stats_now(&self) -> Option<Arc<ReplicationStats>> {
        self.replication_stats.clone().map(|handle| concrete::<ReplicationStats>(handle))
    }
    fn pool_now(&self) -> Option<Arc<ReplicationPool>> {
        self.replication_pool.get_non_blocking().map(|handle| concrete::<ReplicationPool>(handle))
    }
    fn pool(&self) -> impl std::future::Future<Output = Option<Arc<ReplicationPool>>> + Send {
        async move { self.replication_pool.get_value().await.map(|handle| concrete::<ReplicationPool>(handle)) }
    }
}

/// The statistics of a process whose replication background runs.
pub fn concrete_replication_stats(replication: &ReplState) -> Arc<ReplicationStats> {
    replication.stats_now().expect("replication stats not initialised")
}

/// The ILM and heal hooks of the replication over a process state.
pub struct ReplicationSchedulingService(pub &'static AppState);

/// Installs the hooks the ILM expiry paths and the heal call (the replication background installs them too).
pub fn install_replication_scheduling(app: &'static AppState) {
    app.repl.scheduling.svc_set(Some(Arc::new(ReplicationSchedulingService(app))));
}
