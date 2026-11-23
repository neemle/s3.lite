use parking_lot::RwLock as PLRwLock;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use const_format::concatcp;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_policy::domain::policy;
use s3lite_s3client::pkg::set;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::reloc::iam::iam_user_type::IAMUserType;

// `cmd::config::sysConfigPrefix` (not part of this crate yet): the config prefix inside the meta bucket.
const SYS_CONFIG_PREFIX: &str = "config";

// IAM configuration directory.
pub const IAM_CONFIG_PREFIX: &str = concatcp!(SYS_CONFIG_PREFIX, "/iam");

// IAM users directory.
pub const IAM_CONFIG_USERS_PREFIX: &str = concatcp!(IAM_CONFIG_PREFIX, "/users/");

// IAM service accounts directory.
pub const IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX: &str = concatcp!(IAM_CONFIG_PREFIX, "/service-accounts/");

// IAM groups directory.
pub const IAM_CONFIG_GROUPS_PREFIX: &str = concatcp!(IAM_CONFIG_PREFIX, "/groups/");

// IAM policies directory.
pub const IAM_CONFIG_POLICIES_PREFIX: &str = concatcp!(IAM_CONFIG_PREFIX, "/policies/");

// IAM sts directory.
pub const IAM_CONFIG_STS_PREFIX: &str = concatcp!(IAM_CONFIG_PREFIX, "/sts/");

// IAM Policy DB prefixes.
pub const IAM_CONFIG_POLICY_DB_PREFIX: &str = concatcp!(IAM_CONFIG_PREFIX, "/policydb/");

pub const IAM_CONFIG_POLICY_DB_USERS_PREFIX: &str = concatcp!(IAM_CONFIG_POLICY_DB_PREFIX, "users/");

pub const IAM_CONFIG_POLICY_DBSTS_USERS_PREFIX: &str = concatcp!(IAM_CONFIG_POLICY_DB_PREFIX, "sts-users/");

pub const IAM_CONFIG_POLICY_DB_SERVICE_ACCOUNTS_PREFIX: &str = concatcp!(IAM_CONFIG_POLICY_DB_PREFIX, "service-accounts/");

pub const IAM_CONFIG_POLICY_DB_GROUPS_PREFIX: &str = concatcp!(IAM_CONFIG_POLICY_DB_PREFIX, "groups/");

// IAM identity file which captures identity credentials.
pub const IAM_IDENTITY_FILE: &str = "identity.json";

// IAM policy file which provides policies for each users.
pub const IAM_POLICY_FILE: &str = "policy.json";

// IAM group members file
pub const IAM_GROUP_MEMBERS_FILE: &str = "members.json";

pub const UNKNOWN_IAM_USER_TYPE: IAMUserType = -1;

pub const REG_USER: IAMUserType = 0;

pub const STS_USER: IAMUserType = 1;

pub const SVC_USER: IAMUserType = 2;

// Types of users configured in the server.
// This mode uses the internal users system in s3.lite.
pub const SRV_USERS_SYS_TYPE: &str = "MinIOUsersSys";

// This mode uses users and groups from a configured LDAP
// server.
pub const LDAP_USERS_SYS_TYPE: &str = "LDAPUsersSys";

pub const STATUS_ENABLED: &str = "enabled";

pub const STATUS_DISABLED: &str = "disabled";

// JWT / LDAP claim keys of the credentials the IAM system issues (the STS handlers and the admin handlers
// build claims with these names; moved down from cmd::sts_handlers).
pub const EXP_CLAIM: &str = "exp";

pub const LDAP_USER: &str = "ldapUser";

// this is a key name for a normalized DN value
pub const LDAP_ACTUAL_USER: &str = "ldapActualUser";

// this is a key name for the actual DN value
pub const LDAP_USER_N: &str = "ldapUsername";

// this is a key name for the short/login username
// Claim key-prefix for LDAP attributes
pub const LDAP_ATTRIB_PREFIX: &str = "ldapAttrib_";
