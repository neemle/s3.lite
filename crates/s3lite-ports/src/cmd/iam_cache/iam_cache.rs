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

// iamCache contains in-memory cache of IAM data.
pub struct IamCache {
    pub updated_at: Timestamp,
    pub revisions: Option<Arc<IamRevisionIndex>>,

    // map of policy names to policy definitions
    pub iam_policy_docs_map: HashMap<String, PolicyDoc>,

    // map of regular username to credentials
    pub iam_users_map: HashMap<String, UserIdentity>,
    // map of regular username to policy names
    pub iam_user_policy_map: Arc<MappedPolicyMap>,

    // STS accounts are loaded on demand and not via the periodic IAM reload.
    // map of STS access key to credentials
    pub iam_sts_accounts_map: HashMap<String, UserIdentity>,
    // map of STS access key to policy names
    pub iam_sts_policy_map: Arc<MappedPolicyMap>,

    // map of group names to group info
    pub iam_groups_map: HashMap<String, GroupInfo>,
    // map of user names to groups they are a member of
    pub iam_user_group_memberships: HashMap<String, set::StringSet>,
    // map of group names to policy names
    pub iam_group_policy_map: Arc<MappedPolicyMap>,
}

impl IamCache {
// buildUserGroupMemberships - builds the memberships map. IMPORTANT:
    // Assumes that c.Lock is held by caller.
    pub fn build_user_group_memberships(&mut self) {
        let groups: Vec<(String, GroupInfo)> = self.iam_groups_map.iter().map(|(k, info)| (k.clone(), info.clone())).collect();
        for (group, gi) in groups {
            self.update_group_memberships_map(&group, Some(&gi));
        }
    }

// updateGroupMembershipsMap - updates the memberships map for a
    // group. IMPORTANT: Assumes c.Lock() is held by caller.
    pub fn update_group_memberships_map(&mut self, group: &str, gi: Option<&GroupInfo>) {
        let Some(gi) = gi else { return };
        for member in &gi.members {
            if !self.group_member_allowed(member, &gi.member_grants.get(member).cloned().unwrap_or_default(), &gi.revoked_before) {
                continue;
            }
            let groups = self.iam_user_group_memberships.get(member).cloned();
            let groups = match groups {
                None => set::create_string_set(vec![group.to_string()]),
                Some(mut groups) => {
                    groups.add_entry(group);
                    groups
                }
            };
            self.iam_user_group_memberships.insert(member.clone(), groups);
        }
    }

// removeGroupFromMembershipsMap - removes the group from every member
    // in the cache. IMPORTANT: Assumes c.Lock() is held by caller.
    pub fn remove_group_from_memberships_map(&mut self, group: &str) {
        let entries: Vec<(String, set::StringSet)> = self.iam_user_group_memberships.iter().map(|(k, memberships)| (k.clone(), memberships.clone())).collect();
        for (member, mut groups) in entries {
            if !groups.includes(group) {
                continue;
            }
            groups.remove_entries(group);
            self.iam_user_group_memberships.insert(member, groups);
        }
    }
}
