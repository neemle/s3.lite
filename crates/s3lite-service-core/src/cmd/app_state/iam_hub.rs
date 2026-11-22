//! What the process state holds for IAM: the narrow ports of `s3lite-ports::hubs::iam` plus the two things whose types
//! live in this crate (the store of the identities and the batch policy snapshot). The IAM service itself is a crate of its
//! own (`s3lite-iam`); nothing in this crate names it.
#![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use crate::pkg::policy;
use s3lite_ports::hubs::iam::IamHub;
use std::sync::Arc;

/// The store of identities, policies and mappings (cache plus persistence) the IAM service works on.
pub trait IamStoreAccess: Send + Sync {
    /// The store once the IAM system is initialized (panics before).
    fn store(&self) -> Arc<IAMStoreSys>;
    /// The store when the IAM system has one yet.
    fn try_store(&self) -> Option<Arc<IAMStoreSys>>;
}

/// The batch job authorization asks the IAM service for the local policies of a job principal.
#[async_trait::async_trait]
pub trait IamBatchPolicies: Send + Sync {
    async fn batch_local_policies(
        &self,
        principal: &BatchJobPrincipal,
        args: &policy::Args,
        with_mapped: bool,
        snapshot: Option<&BatchPolicySnapshot>,
    ) -> Result<(Option<policy::Policy>, Option<policy::Policy>)>;
}

/// The one object the process state holds for IAM; consumers upcast it to the narrow trait they need.
pub trait IamHandle: IamHub + IamStoreAccess + IamBatchPolicies + HubAny {}

impl<T: IamHub + IamStoreAccess + IamBatchPolicies + HubAny> IamHandle for T {}
