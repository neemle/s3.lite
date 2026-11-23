//! Typed access to the concrete bucket target registry and replication statistics behind the slots of the process state (`app.repl`):
//! the slots hold the narrow-port handles so that the core never names the concrete types.
#![warn(unused_must_use)]
use crate::bucket_replication_stats::ReplicationStats;
use crate::bucket_targets::BucketTargetSys;
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_service_core::cmd::hub_ports::{BucketTargetsHandle, HubAny};
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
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
