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
use crate::cmd::iam_cache::iam_cache_2::iam_replication_time;
use crate::cmd::iam_cache::iam_group_grants::IamGroupGrants;
use crate::cmd::iam_cache::member_grant_mode::MemberGrantMode;
use crate::cmd::iam_cache::iam_record_boundary::IamRecordBoundary;

impl IamCache {
pub fn effective_group_members(&self, gi: &GroupInfo) -> Vec<String> {
        let iam_cache = self;
        let mut members: Vec<String> = Vec::new();
        for member in gi.members.iter() {
            if iam_cache.group_member_allowed(member, &gi.member_grants.get(member).cloned().unwrap_or_default(), &gi.revoked_before) {
                members.push(member.clone());
            }
        }
        members
    }

pub fn effective_user_groups(&self, user: &str) -> Vec<String> {
        let iam_cache = self;
        let mut groups: Vec<String> = Vec::new();
        let memberships = match iam_cache.iam_user_group_memberships.get(user) {
            Some(mapping_groups) => mapping_groups.to_slice(),
            None => Vec::new(),
        };
        for group in memberships {
            let found = iam_cache.iam_groups_map.get(&group);
            let ok = found.is_some();
            let mut gi = found.cloned().unwrap_or_default();
            let revision_index = match &iam_cache.revisions {
                Some(rev) => rev.get(&get_group_info_path(&group)),
                None => IamRevision::default(),
            };
            if revision_index.revoked_before.is_after(&gi.revoked_before) {
                gi.revoked_before = revision_index.revoked_before.clone();
            }
            if ok && !revision_index.deleted && iam_cache.group_member_allowed(user, &gi.member_grants.get(user).cloned().unwrap_or_default(), &gi.revoked_before) {
                groups.push(group);
            }
        }
        groups
    }

pub fn add_group_members(&self, ctx: &Ctx, mut gi: GroupInfo, members: &[String]) -> (GroupInfo, Result<()>) {
        let grants = ctx.value::<IamGroupGrants>().map(|group_grants| group_grants.0);
        if let Some(boundary) = ctx.value::<IamRecordBoundary>().map(|group_grants| group_grants.0)
            && boundary.is_after(&gi.revoked_before) {
                gi.revoked_before = boundary;
            }
        let (origin, replicated) = iam_replication_time(ctx);
        gi.updated_at = utc_now();
        if replicated {
            gi.updated_at = origin.clone();
        }
        let grant = MemberGrantMode { origin, replicated, grants };
        let res = self.merge_group_members(&mut gi, members, &grant);
        (gi, res)
    }

// mergeGroupMembers - adds the members to the group record, each one with the time of its grant.
    pub(super) fn merge_group_members(&self, gi: &mut GroupInfo, members: &[String], grant: &MemberGrantMode) -> Result<()> {
        let mut current = set::create_string_set(&gi.members);
        for member in members {
            let at = if grant.replicated {
                self.replicated_grant_time(gi, &current, member, grant)?
            } else {
                self.local_grant_time(gi, &current, member)
            };
            let Some(at) = at else { continue };
            self.check_group_member_user(member)?;
            let previous = gi.member_grants.get(member).cloned().unwrap_or_default();
            if previous.is_after(&at) {
                continue;
            }
            current.add_entry(member);
            gi.member_grants.insert(member.clone(), at);
        }
        gi.members = current.to_slice();
        gi.members.sort();
        Ok(())
    }

// replicatedGrantTime - the grant time of a member of a replicated group record; `None` when the member is not granted.
    pub(super) fn replicated_grant_time(&self, gi: &GroupInfo, current: &set::StringSet, member: &str, grant: &MemberGrantMode) -> Result<Option<Timestamp>> {
        let revocation = self.user_revocation(member);
        let at = match &grant.grants {
            Some(grants) => {
                let at = grants.get(member).cloned().unwrap_or_default();
                if at.is_after(&grant.origin) {
                    return Err(anyhow::Error::new(RequestError::InvalidArgument));
                }
                at
            }
            // Legacy snapshots cannot prove a post-revocation grant.
            None if !revocation.revoked_before.is_zero() || revocation.deleted || !gi.revoked_before.is_zero() => return Ok(None),
            None if current.includes(member) => return Ok(None),
            None => gi.updated_at.clone(),
        };
        Ok(self.group_member_allowed(member, &at, &gi.revoked_before).then_some(at))
    }

// localGrantTime - the grant time of a member added by an edit of the group; `None` when the member keeps its grant.
    pub(super) fn local_grant_time(&self, gi: &mut GroupInfo, current: &set::StringSet, member: &str) -> Option<Timestamp> {
        let revocation = self.user_revocation(member);
        let prev_grant = gi.member_grants.get(member).cloned().unwrap_or_default();
        if current.includes(member) && self.group_member_allowed(member, &prev_grant, &gi.revoked_before) {
            return None; // Editing the group is not reissuing every grant.
        }
        let mut at = gi.updated_at.clone();
        for boundary in [gi.revoked_before, revocation.revoked_before, prev_grant] {
            if !at.is_after(&boundary) {
                at = boundary + Duration::from_nanos(1);
            }
        }
        if at.is_after(&gi.updated_at) {
            gi.updated_at = at.clone();
        }
        Some(at)
    }

// checkGroupMemberUser - only a regular user that exists can be a member of a group.
    pub(super) fn check_group_member_user(&self, member: &str) -> Result<()> {
        let Some(user) = self.iam_users_map.get(member) else {
            return Err(anyhow::Error::new(IamError::NoSuchUser));
        };
        if user.credentials.is_temp() || user.credentials.is_service_account() {
            return Err(anyhow::Error::new(IamError::IAMActionNotAllowed));
        }
        Ok(())
    }
}

impl IamCache {
/// A temporary (STS) credential of a disabled internal user is dead as long as the user is disabled; its parent can be
    /// absent from the map (LDAP, OpenID, deleted: the revision index covers those), which is not a disabled parent.
    pub fn parent_disabled(&self, cred: &s3lite_auth::auth::Credentials) -> bool {
        cred.is_temp()
            && !cred.is_service_account()
            && self.iam_users_map.get(&cred.parent_user).is_some_and(|parent| parent.credentials.status == s3lite_auth::auth::ACCOUNT_OFF)
    }

pub fn user_revocation(&self, user: &str) -> IamRevision {
        let iam_cache = self;
        let mut revision_index = match &iam_cache.revisions {
            Some(rev) => rev.parent_revision(user),
            None => IamRevision::default(), // nil *iamRevisionIndex
        };
        if let Some(identity) = iam_cache.iam_users_map.get(user)
            && identity.revoked_before.is_after(&revision_index.revoked_before) {
                revision_index.revoked_before = identity.revoked_before.clone();
            }
        revision_index
    }

// mappingAllowed asks the revision index whether a policy mapping survives the persisted deletions and revocation
    // boundaries. Go calls the method on the possibly nil `*iamRevisionIndex`, which then answers from the mapping alone
    // (nothing is revoked or deleted in an index that does not exist); a cache that was not loaded through a store has no
    // index yet and must not panic on a lookup.
    pub fn mapping_allowed(&self, path: &str, mp: &MappedPolicy) -> bool {
        match &self.revisions {
            Some(rev) => rev.mapping_allowed(path, mp),
            None => !mp.deleted,
        }
    }

pub(crate) fn group_member_allowed(&self, member: &str, granted_at: &Timestamp, group_boundary: &Timestamp) -> bool {
        let iam_cache = self;
        let revocation = iam_cache.user_revocation(member);
        !revocation.deleted && (revocation.revoked_before.is_zero() || granted_at.is_after(&revocation.revoked_before)) && (group_boundary.is_zero() || granted_at.is_after(group_boundary))
    }
}

impl IamCache {
// Apply the persisted commit boundary even before dependent cache cleanup has
    // completed. The map namespace is part of the authorization record's identity.
    pub fn cached_mapped_policy(&self, name: &str, user_type: IAMUserType, is_group: bool) -> (MappedPolicy, bool) {
        let iam_cache = self;
        let policies = if is_group {
            &iam_cache.iam_group_policy_map
        } else if user_type == STS_USER {
            &iam_cache.iam_sts_policy_map
        } else {
            &iam_cache.iam_user_policy_map
        };
        match policies.get(name).map(|entry| entry.value().clone()) {
            Some(mp) if iam_cache.mapping_allowed(&get_mapped_policy_path(name, user_type, is_group), &mp) => (mp, true),
            _ => (MappedPolicy::default(), false),
        }
    }
}
