use crate::cmd::*;
use crate::prelude::*;
use crate::pkg::ldap as xldap;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, ZipBuf, parent_or_self};
use crate::admin_types;
use crate::pkg::policy;
use s3lite_time::Timestamp;
use crate::internal::{auth, logger};
use s3lite_ctx::Ctx;
use crate::internal::config::dns;

/// The most a group update request carries.
pub(super) const MAX_GROUP_UPDATE_BODY: usize = 4 << 20;

pub const ALL_POLICIES_FILE: &str = "policies.json";

pub(crate) const ALL_USERS_FILE: &str = "users.json";

pub(crate) const ALL_GROUPS_FILE: &str = "groups.json";

pub const ALL_SVC_ACCTS_FILE: &str = "svcaccts.json";

pub(crate) const USER_POLICY_MAPPINGS_FILE: &str = "user_mappings.json";

pub(crate) const GROUP_POLICY_MAPPINGS_FILE: &str = "group_mappings.json";

pub(crate) const STS_USER_POLICY_MAPPINGS_FILE: &str = "stsuser_mappings.json";

pub const IAM_ASSETS_DIR: &str = "iam-assets";

pub static IAM_EXPORT_FILES: [&str; 7] = [
    ALL_POLICIES_FILE,
    ALL_USERS_FILE,
    ALL_GROUPS_FILE,
    ALL_SVC_ACCTS_FILE,
    USER_POLICY_MAPPINGS_FILE,
    GROUP_POLICY_MAPPINGS_FILE,
    STS_USER_POLICY_MAPPINGS_FILE,
];

/// The largest IAM import (a zip of the IAM documents) that is read into memory.
pub(super) const MAX_IAM_IMPORT_SIZE: usize = 1 << 30;
