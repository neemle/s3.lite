//! What the process state holds for IAM: the narrow ports of `s3lite-ports::hubs::iam` plus the two things whose types
//! live in this crate (the store of the identities and the batch policy snapshot). The IAM service itself is a crate of its
//! own (`s3lite-iam`); nothing in this crate names it.
#![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use crate::pkg::policy;
use s3lite_ports::hubs::iam::IamHub;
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

/// The IAM revision protocol of a peer's call (site replication).
#[async_trait::async_trait]
pub trait IamRevisionProtocol: Send + Sync {
    async fn peer_iam_revisions(&self, app: &'static AppState, ctx: &Ctx, batch_json: &[u8]) -> Result<s3lite_sitepb::pb::IamRevisionsReply>;
}

/// The one object the process state holds for IAM; consumers upcast it to the narrow trait they need.
pub trait IamHandle: IamHub + IamBatchPolicies + IamRevisionProtocol + HubAny {}

impl<T: IamHub + IamBatchPolicies + IamRevisionProtocol + HubAny> IamHandle for T {}
