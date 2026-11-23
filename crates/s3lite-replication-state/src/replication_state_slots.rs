//! Typed access to the concrete bucket target registry and replication statistics behind the slots of the process state (`app.repl`):
//! the slots hold the narrow-port handles so that the core never names the concrete types.
#![warn(unused_must_use)]
use crate::bucket_replication_stats::ReplicationStats;
use crate::bucket_targets::BucketTargetSys;
use s3lite_service_core::cmd::hub_ports::{BucketTargetsHandle, HubAny};
use crate::Engine as _;
use s3lite_erasure::prelude::Engine as _;
use s3lite_etcd::cmd::Engine as _;
use s3lite_ports::prelude::Engine as _;
use s3lite_service_core::prelude::Engine as _;
use s3lite_types::prelude::Engine as _;
use s3lite_xl_storage::prelude::Engine as _;
use std::sync::Arc;

/// The concrete replication state types of a process state.
pub trait ReplicationStateSlots {
    /// The bucket target registry (panics like any empty slot when it was not installed).
    fn targets(&self) -> Arc<BucketTargetSys>;
    /// The replication statistics, when the replication background was started.
    fn stats_now(&self) -> Option<Arc<ReplicationStats>>;
}

/// The concrete type behind a slot handle.
pub fn concrete_of_slot<T: Send + Sync + 'static>(handle: Arc<dyn HubAny>) -> Arc<T> {
    handle.hub_into_any_arc().downcast::<T>().unwrap_or_else(|_| panic!("the replication slot holds {}", std::any::type_name::<T>()))
}

impl ReplicationStateSlots for ReplState {
    fn targets(&self) -> Arc<BucketTargetSys> {
        let handle: Arc<dyn BucketTargetsHandle> = self.bucket_target_sys.svc_arc().expect("the bucket target registry is installed");
        concrete_of_slot::<BucketTargetSys>(handle)
    }
    fn stats_now(&self) -> Option<Arc<ReplicationStats>> {
        self.replication_stats.clone().map(|handle| concrete_of_slot::<ReplicationStats>(handle))
    }
}

/// The statistics of a process whose replication background runs.
pub fn concrete_replication_stats(replication: &ReplState) -> Arc<ReplicationStats> {
    replication.stats_now().expect("replication stats not initialised")
}
