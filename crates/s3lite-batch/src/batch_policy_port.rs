//! The port the batch job authorization asks of the IAM service (the IAM crate implements it and installs it with the IAM system).
#![warn(unused_must_use)]
use anyhow::anyhow;
use async_trait::async_trait;
use crate::batch_principal::BatchJobPrincipal;
use s3lite_ctx::Ctx;
use s3lite_service_core::cmd::hub_ports::HubSlot;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::pkg::policy;
use anyhow::Result;
use std::sync::Arc;

/// The snapshot of the identity store a batch job authorization reads under one lock (opaque here: the IAM service made it).
pub trait BatchPolicySnapshotHandle: Send + Sync + 'static {
    fn as_any(&self) -> &dyn std::any::Any;
}

/// The batch job authorization asks the IAM service for the local policies of a job principal.
#[async_trait::async_trait]
pub trait IamBatchPolicies: Send + Sync {
    /// Takes the snapshot of the store (the writer mutex, then the cache read lock); it is released when it is dropped.
    async fn batch_snapshot(&self, ctx: &Ctx) -> Box<dyn BatchPolicySnapshotHandle>;
    async fn batch_local_policies(
        &self,
        principal: &BatchJobPrincipal,
        args: &policy::Args,
        with_mapped: bool,
        snapshot: Option<&dyn BatchPolicySnapshotHandle>,
    ) -> Result<(Option<policy::Policy>, Option<policy::Policy>)>;
}


/// The object the process state holds for the port.
pub struct BatchPoliciesPort(pub Arc<dyn IamBatchPolicies>);

s3lite_service_core::impl_hub_any!(BatchPoliciesPort);

/// Typed access to the batch policy port of a process state.
pub trait IamBatchSlots {
    /// The port (panics when no IAM system was installed).
    fn batch_policies(&self) -> Arc<dyn IamBatchPolicies>;
    /// Installs the port (the IAM crate does it with the IAM system).
    fn install_batch_policies(&self, port: Arc<dyn IamBatchPolicies>);
}

impl IamBatchSlots for IamState {
    fn batch_policies(&self) -> Arc<dyn IamBatchPolicies> {
        self.batch_policies.concrete::<BatchPoliciesPort>().0.clone()
    }
    fn install_batch_policies(&self, port: Arc<dyn IamBatchPolicies>) {
        self.batch_policies.install_concrete(Arc::new(BatchPoliciesPort(port)));
    }
}
