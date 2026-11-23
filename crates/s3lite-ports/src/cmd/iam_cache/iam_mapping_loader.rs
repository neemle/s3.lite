use s3lite_time::Timestamp;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_types::domain::types::typed_errors::{IamError, RequestError};
use s3lite_types::reloc::iam::{
    GroupInfo, IAMUserType, IamRevision, IamRevisionIndex, LDAP_USERS_SYS_TYPE, MappedPolicy,
    MappedPolicyMap, PolicyDoc, REG_USER, SRV_USERS_SYS_TYPE, STATUS_DISABLED, STS_USER,
    UserIdentity, UsersSysType, get_group_info_path, get_mapped_policy_path,
};
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use crate::s3_client::pkg::set;
use s3lite_ctx::Ctx;
use s3lite_auth::jwt;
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
