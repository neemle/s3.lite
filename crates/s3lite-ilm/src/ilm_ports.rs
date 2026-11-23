//! Typed access to the lifecycle services behind the slots of the process state (`app.ilm`): the core only keeps the objects, this
//! crate and the crates above it read the concrete types back here.
#![warn(unused_must_use)]
use anyhow::anyhow;
use async_trait::async_trait;
use crate::lowered::{ExpiryState, LifecycleSys, TransitionState};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::{
    BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries, BucketPolicyQueries,
    BucketQuotaQueries, BucketVersioningQueries,
};
use s3lite_service_core::cmd::hub_ports::{
    ExpiryFigures, ExpiryStateHandle, HubAny, LifecycleSysHandle, LifecycleTrace,
    ReplicationStatsReports, TransitionStateHandle,
};
use s3lite_types::cmd::ObjectInfo;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::Arc;

s3lite_service_core::impl_hub_any!(ExpiryState, TransitionState, LifecycleSys);

impl ExpiryStateHandle for ExpiryState {
    fn figures(&self) -> ExpiryFigures {
        ExpiryFigures {
            pending_tasks: self.pending_tasks(),
            missed_tasks: self.stats.missed_tasks(),
            missed_free_versions: self.stats.missed_free_vers_tasks(),
            missed_tier_journal_tasks: self.stats.missed_tier_journal_tasks(),
            workers: self.stats.num_workers(),
        }
    }
    fn set_worker_count(self: Arc<Self>, worker_count: i32) {
        ExpiryState::resize_workers(&self, worker_count)
    }
}

impl TransitionStateHandle for TransitionState {
    fn pending_tasks(&self) -> usize {
        TransitionState::pending_tasks(self)
    }
    fn active_tasks(&self) -> i64 {
        TransitionState::active_tasks(self)
    }
    fn missed_immediate_tasks(&self) -> i64 {
        TransitionState::missed_immediate_tasks(self)
    }
    fn set_worker_count(self: Arc<Self>, worker_count: i32) {
        TransitionState::update_workers(&self, worker_count)
    }
}

#[async_trait::async_trait]
impl LifecycleSysHandle for LifecycleSys {
    async fn get_value(&self, bucket_name: &str) -> anyhow::Result<crate::internal::bucket::lifecycle::Lifecycle> {
        LifecycleSys::get_value(self, bucket_name).await
    }
    fn trace(&self, object: ObjectInfo) -> LifecycleTrace {
        LifecycleSys::trace(self, object)
    }
}

/// The concrete lifecycle services of a process state.
pub trait IlmSlots {
    /// The expiry workers, once the background was started.
    fn expiry_state_now(&self) -> Option<Arc<ExpiryState>>;
    fn set_expiry_state(&self, state: Arc<ExpiryState>);
    /// The transition workers, once the background was started.
    fn transition_state_now(&self) -> Option<Arc<TransitionState>>;
    fn set_transition_state(&self, state: Arc<TransitionState>);
    /// The lifecycle system over the bucket metadata (panics when it was not installed).
    fn lifecycle_sys(&self) -> Arc<LifecycleSys>;
    fn lifecycle_sys_now(&self) -> Option<Arc<LifecycleSys>>;
    fn set_lifecycle_sys(&self, system: Arc<LifecycleSys>);
}

impl IlmSlots for IlmState {
    fn expiry_state_now(&self) -> Option<Arc<ExpiryState>> {
        self.expiry_state.as_ref().map(|handle| downcast::<ExpiryState>(handle))
    }
    fn set_expiry_state(&self, state: Arc<ExpiryState>) {
        self.expiry_state.svc_set(Some(state));
    }
    fn transition_state_now(&self) -> Option<Arc<TransitionState>> {
        self.transition_state.as_ref().map(|handle| downcast::<TransitionState>(handle))
    }
    fn set_transition_state(&self, state: Arc<TransitionState>) {
        self.transition_state.svc_set(Some(state));
    }
    fn lifecycle_sys(&self) -> Arc<LifecycleSys> {
        self.lifecycle_sys_now().expect("the lifecycle system is installed")
    }
    fn lifecycle_sys_now(&self) -> Option<Arc<LifecycleSys>> {
        self.lifecycle_sys.as_ref().map(|handle| downcast::<LifecycleSys>(handle))
    }
    fn set_lifecycle_sys(&self, system: Arc<LifecycleSys>) {
        self.lifecycle_sys.svc_set(Some(system));
    }
}

fn downcast<T: Send + Sync + 'static>(handle: Arc<impl HubAny + ?Sized>) -> Arc<T> {
    handle.hub_into_any_arc().downcast::<T>().unwrap_or_else(|_| panic!("the slot holds another type than {}", std::any::type_name::<T>()))
}
