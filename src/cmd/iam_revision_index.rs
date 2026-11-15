//! PORT OF go-src/cmd/iam-revision-index.go (220 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use parking_lot::RwLock as PLRwLock;
use crate::internal::auth;
use crate::vendor::time;

pub use s3lite_types::reloc::iam::{iamParentRevision, iamRevisionIndex, iamRevisionIndexState};

impl iamCache {
    pub fn userRevocation(&self, user: &str) -> iamRevision {
        let c = self;
        let mut r = match &c.revisions {
            Some(rev) => rev.parentRevision(user),
            None => iamRevision::default(), // nil *iamRevisionIndex
        };
        if let Some(u) = c.iamUsersMap.get(user) {
            if u.RevokedBefore.After(&r.RevokedBefore) {
                r.RevokedBefore = u.RevokedBefore.clone();
            }
        }
        return r;
    }

    pub fn groupMemberAllowed(&self, member: &str, grantedAt: &time::Time, groupBoundary: &time::Time) -> bool {
        let c = self;
        let r = c.userRevocation(member);
        return !r.Deleted && (r.RevokedBefore.IsZero() || grantedAt.After(&r.RevokedBefore)) && (groupBoundary.IsZero() || grantedAt.After(groupBoundary));
    }
}

pub use s3lite_types::reloc::iam::iamMappingParentPath;

impl iamCache {
    // Apply the persisted commit boundary even before dependent cache cleanup has
    // completed. The map namespace is part of the authorization record's identity.
    pub fn cachedMappedPolicy(&self, name: &str, userType: IAMUserType, isGroup: bool) -> (MappedPolicy, bool) {
        let c = self;
        let (mp, ok): (MappedPolicy, bool);
        if isGroup {
            (mp, ok) = c.iamGroupPolicyMap.Load(&name.to_string());
        } else if userType == stsUser {
            (mp, ok) = c.iamSTSPolicyMap.Load(&name.to_string());
        } else {
            (mp, ok) = c.iamUserPolicyMap.Load(&name.to_string());
        }
        if !ok || !c.revisions.as_ref().unwrap().mappingAllowed(&getMappedPolicyPath(name, userType, isGroup), &mp) {
            return (MappedPolicy::default(), false);
        }
        return (mp, true);
    }
}

// iamRevisionIndex::parentRevision lives next to the type (s3lite-types reloc::iam).
