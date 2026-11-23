use crate::prelude::*;

pub const USERS_LIST_KEY: &str = "users/";

pub const SVC_ACC_LIST_KEY: &str = "service-accounts/";

pub const GROUPS_LIST_KEY: &str = "groups/";

pub const POLICIES_LIST_KEY: &str = "policies/";

pub const STS_LIST_KEY: &str = "sts/";

pub const POLICY_DB_PREFIX: &str = "policydb/";

pub const POLICY_DB_USERS_LIST_KEY: &str = "policydb/users/";

pub const POLICY_DBSTS_USERS_LIST_KEY: &str = "policydb/sts-users/";

pub const POLICY_DB_GROUPS_LIST_KEY: &str = "policydb/groups/";

pub const MAX_IAM_LOAD_OP_TIME: Duration = Duration::from_secs(5);

// How many IAM records one batch of the cache load reads at once.
pub(super) const IAM_LOAD_PARALLELISM: usize = 32;
