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
use crate::cmd::admin_handlers_users::constants::{GROUP_POLICY_MAPPINGS_FILE, STS_USER_POLICY_MAPPINGS_FILE, USER_POLICY_MAPPINGS_FILE};

/// The policy mapping files of an import: of the users, of the groups and of the STS users.
#[derive(Clone, Copy)]
pub(super) enum Mapping {
    User,
    Group,
    Sts,
}

impl Mapping {
pub(super) fn file(self) -> &'static str {
        match self {
            Mapping::User => USER_POLICY_MAPPINGS_FILE,
            Mapping::Group => GROUP_POLICY_MAPPINGS_FILE,
            Mapping::Sts => STS_USER_POLICY_MAPPINGS_FILE,
        }
    }

pub(super) fn user_type(self) -> IAMUserType {
        match self {
            Mapping::User => REG_USER,
            Mapping::Group => UNKNOWN_IAM_USER_TYPE,
            Mapping::Sts => STS_USER,
        }
    }

pub(super) fn is_group(self) -> bool {
        matches!(self, Mapping::Group)
    }

/// Mappings of the groups and of the STS users are normalized (to DNs) when LDAP is enabled.
    pub(super) fn normalized_with_ldap(self) -> bool {
        !matches!(self, Mapping::User)
    }

/// The mappings of temporary users are not changed by an import.
    pub(super) fn rejects_temp_users(self) -> bool {
        !matches!(self, Mapping::Group)
    }
}
