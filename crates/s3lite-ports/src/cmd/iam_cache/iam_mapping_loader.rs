use s3lite_types::reloc::iam::{
    GroupInfo,
    MappedPolicyMap, UsersSysType,
};
use crate::prelude::Result;
use std::collections::HashMap;
use s3lite_ctx::Ctx;
use crate::ports::iam::MappedPolicyKey;

// iamMappingLoader is what policyDBGet and policyDBGetGroups need of the
// store: the identity backend in use and the loads of a mapping or a group
// the cache does not hold. *the IAM store loads under the lock its caller
// holds; a caller that must not hold the cache lock across a storage read
// wraps it (see batchPolicySnapshot).
#[async_trait::async_trait]
pub trait IamMappingLoader: Send + Sync {
    fn get_users_sys_type(&self) -> UsersSysType;
    async fn load_group(&self, ctx: &Ctx, group: &str, map: &mut HashMap<String, GroupInfo>) -> Result<()>;
    async fn load_mapped_policy(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap) -> Result<()>;
}
