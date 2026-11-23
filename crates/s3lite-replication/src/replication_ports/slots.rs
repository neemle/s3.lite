//! Typed access to the concrete replication types behind the three slots of the process state (`app.repl`): the slots hold
//! the narrow-port handles so that the core never names the concrete types; this crate's code and the inbound adapters that
//! need the concrete object ask here.
#![warn(unused_must_use)]
use crate::bucket_replication::ReplicationPool;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication_state::replication_state_slots::concrete_of_slot;
use s3lite_service_core::cmd::{
    AppState, BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries,
    BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries,
};
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, ReplicationStatsReports};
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

/// The concrete replication pool of a process state.
pub trait ReplicationSlots {
    /// The replication pool, when the replication background was started.
    fn pool_now(&self) -> Option<Arc<ReplicationPool>>;
    /// The replication pool once the boot sets it.
    fn pool(&self) -> impl std::future::Future<Output = Option<Arc<ReplicationPool>>> + Send;
}

impl ReplicationSlots for ReplState {
    fn pool_now(&self) -> Option<Arc<ReplicationPool>> {
        self.replication_pool.get_non_blocking().map(|handle| concrete_of_slot::<ReplicationPool>(handle))
    }
    fn pool(&self) -> impl std::future::Future<Output = Option<Arc<ReplicationPool>>> + Send {
        async move { self.replication_pool.get_value().await.map(|handle| concrete_of_slot::<ReplicationPool>(handle)) }
    }
}

/// The ILM and heal hooks of the replication over a process state.
pub struct ReplicationSchedulingService(pub &'static AppState);

/// Installs the hooks the ILM expiry paths and the heal call (the replication background installs them too).
pub fn install_replication_scheduling(app: &'static AppState) {
    app.repl.scheduling.svc_set(Some(Arc::new(ReplicationSchedulingService(app))));
}
