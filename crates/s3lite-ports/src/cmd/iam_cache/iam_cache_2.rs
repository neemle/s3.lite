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
use crate::cmd::iam_cache::iam_cache::IamCache;
use crate::cmd::iam_cache::iam_replication_at::IamReplicationAt;

pub fn new_iam_cache() -> IamCache {
    IamCache {
        updated_at: Timestamp::default(),
        revisions: None,
        iam_policy_docs_map: HashMap::new(),
        iam_users_map: HashMap::new(),
        iam_user_policy_map: Arc::new(MappedPolicyMap::new()),
        iam_sts_accounts_map: HashMap::new(),
        iam_sts_policy_map: Arc::new(MappedPolicyMap::new()),
        iam_groups_map: HashMap::new(),
        iam_user_group_memberships: HashMap::new(),
        iam_group_policy_map: Arc::new(MappedPolicyMap::new()),
    }
}

// joinGroupPolicies - the policies of every group, or the joined errors of the groups that failed to load.
pub(super) fn join_group_policies(mut policies: Vec<String>, results: Vec<Result<Vec<String>>>) -> Result<Vec<String>> {
    let mut errs: Vec<Option<Error>> = Vec::new();
    for result in results {
        match result {
            Ok(value) => policies.extend(value),
            Err(error) => errs.push(Some(error)),
        }
    }
    match s3lite_errkit::ErrorSet::join(errs) {
        Some(error) => Err(error),
        None => Ok(policies),
    }
}

pub fn iam_replication_time(ctx: &Ctx) -> (Timestamp, bool) {
    match ctx.value::<IamReplicationAt>().map(|replication_at| replication_at.0) {
        Some(at) => (at, true),
        None => (Timestamp::default(), false),
    }
}
