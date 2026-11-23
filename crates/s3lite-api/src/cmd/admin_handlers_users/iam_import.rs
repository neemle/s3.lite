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
use crate::cmd::admin_handlers_users::mapping::Mapping;

/// What an import did, per kind of entity.
#[derive(Default)]
pub(super) struct IamImport {
    pub(super) skipped: admin_types::IAMEntities,
    pub(super) removed: admin_types::IAMEntities,
    pub(super) added: admin_types::IAMEntities,
    pub(super) failed: admin_types::IAMErrEntities,
}

impl IamImport {
pub(super) fn skipped_names(&mut self, mapping: Mapping) -> &mut Vec<String> {
        if mapping.is_group() { &mut self.skipped.groups } else { &mut self.skipped.users }
    }

pub(super) fn added_mappings(&mut self, mapping: Mapping) -> &mut Vec<HashMap<String, Vec<String>>> {
        match mapping {
            Mapping::User => &mut self.added.user_policies,
            Mapping::Group => &mut self.added.group_policies,
            Mapping::Sts => &mut self.added.sts_policies,
        }
    }

pub(super) fn failed_mappings(&mut self, mapping: Mapping) -> &mut Vec<admin_types::IAMErrPolicyEntity> {
        match mapping {
            Mapping::User => &mut self.failed.user_policies,
            Mapping::Group => &mut self.failed.group_policies,
            Mapping::Sts => &mut self.failed.sts_policies,
        }
    }
}
