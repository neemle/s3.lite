//! Items lowered out of `cmd/bucket_policy/part_01_policy_sys` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_types::cmd::BucketPolicyNotFound;
use std::sync::Arc;
use crate::cmd::BucketMetaSlot;
use anyhow::Result;
use crate::cmd::internal_log_if;
use crate::internal::logger;
use s3lite_policy::domain::policy;

// PolicySys - policy subsystem.
pub struct PolicySys {
    pub meta: BucketMetaSlot,
}

impl PolicySys {
    // Get returns stored bucket policy
    pub async fn get_value(&self, bucket: &str) -> Result<Arc<policy::BucketPolicy>> {
        let (policy, _) = self.meta.get_bucket_policy(bucket).await?;
        Ok(policy)
    }

    // IsAllowed - checks given policy args is allowed to continue the Rest API.
    pub async fn is_allowed(&self, args: policy::BucketPolicyArgs) -> bool {
        match self.get_value(&args.bucket_name).await {
            Ok(p) => {
                p.is_allowed(&args)
            }
            Err(error) => {
                // Log unhandled errors.
                if s3lite_errkit::find::<_, BucketPolicyNotFound>(&error).is_none() {
                    internal_log_if(&GLOBAL_CONTEXT, error, &[logger::WARNING_KIND]);
                }

                // As policy is not available for given bucket name, returns IsOwner i.e.
                // operation is allowed only for owner.
                args.is_owner
            }
        }
    }
}

