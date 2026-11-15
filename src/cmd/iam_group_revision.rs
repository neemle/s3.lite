//! PORT OF go-src/cmd/iam-group-revision.go (164 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::s3_client::pkg::set;
use crate::vendor::context::{self, Context};
use crate::vendor::time;

#[derive(Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct iamGroupGrantsKey {}

#[derive(Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct iamGroupMutationKey {}

#[derive(Default, Clone)]
pub struct iamGroupMutation {
    pub Members: Vec<String>,
    pub Remove: bool,
    pub StatusOnly: bool,
}

// Merge the intended mutation with the record read under the distributed
// revision lock, not the older cache used to prepare the request.
pub fn mergeIAMGroupMutation(ctx: &Context, previous: &GroupInfo, next: &mut GroupInfo) {
    let op = match ctx.Value::<iamGroupMutation>(&iamGroupMutationKey {}) {
        Some(op) if !(previous.Deleted || previous.Version == 0) => op,
        _ => return,
    };
    let mut members = set::CreateStringSet(&previous.Members);
    let mut grants: HashMap<String, time::Time> = previous.MemberGrants.clone(); // maps.Clone (nil stays empty)
    if op.StatusOnly {
        // Only the status changes.
    } else if op.Remove {
        for member in op.Members.iter() {
            members.Remove(member);
            grants.remove(member);
        }
        next.Status = previous.Status.clone();
    } else {
        let requested = set::CreateStringSet(&next.Members);
        for member in op.Members.iter() {
            if !requested.Contains(member) {
                continue;
            }
            let at = next.MemberGrants.get(member).cloned().unwrap_or_default();
            if at.Before(&grants.get(member).cloned().unwrap_or_default()) {
                continue;
            }
            members.Add(member);
            grants.insert(member.clone(), at);
        }
        next.Status = previous.Status.clone();
    }
    next.Members = members.ToSlice();
    next.MemberGrants = grants;
    next.Members.sort();
}

// A non-nil map is supplied by the versioned peer envelope, including for
// snapshots. Missing times are unknown, never the snapshot's newer timestamp.
pub fn withIAMGroupGrants(ctx: &Context, grants: HashMap<String, time::Time>) -> Context {
    return context::WithValue(ctx, iamGroupGrantsKey {}, grants);
}

impl iamCache {
    pub fn effectiveGroupMembers(&self, gi: &GroupInfo) -> Vec<String> {
        let c = self;
        let mut members: Vec<String> = Vec::new();
        for member in gi.Members.iter() {
            if c.groupMemberAllowed(member, &gi.MemberGrants.get(member).cloned().unwrap_or_default(), &gi.RevokedBefore) {
                members.push(member.clone());
            }
        }
        return members;
    }

    pub fn effectiveUserGroups(&self, user: &str) -> Vec<String> {
        let c = self;
        let mut groups: Vec<String> = Vec::new();
        let memberships = match c.iamUserGroupMemberships.get(user) {
            Some(m) => m.ToSlice(),
            None => Vec::new(),
        };
        for group in memberships {
            let found = c.iamGroupsMap.get(&group);
            let ok = found.is_some();
            let mut gi = found.cloned().unwrap_or_default();
            let r = match &c.revisions {
                Some(rev) => rev.get(&getGroupInfoPath(&group)),
                None => iamRevision::default(),
            };
            if r.RevokedBefore.After(&gi.RevokedBefore) {
                gi.RevokedBefore = r.RevokedBefore.clone();
            }
            if ok && !r.Deleted && c.groupMemberAllowed(user, &gi.MemberGrants.get(user).cloned().unwrap_or_default(), &gi.RevokedBefore) {
                groups.push(group);
            }
        }
        return groups;
    }

    pub fn addGroupMembers(&self, ctx: &Context, mut gi: GroupInfo, members: &[String]) -> (GroupInfo, Result<()>) {
        let c = self;
        let grantsOpt = ctx.Value::<HashMap<String, time::Time>>(&iamGroupGrantsKey {});
        let versioned = grantsOpt.is_some();
        let grants = grantsOpt.unwrap_or_default();
        if let Some(boundary) = ctx.Value::<time::Time>(&iamRecordBoundaryKey {}) {
            if boundary.After(&gi.RevokedBefore) {
                gi.RevokedBefore = boundary;
            }
        }
        let (origin, replicated) = iamReplicationTime(ctx);
        gi.Members = gi.Members.clone();
        gi.MemberGrants = gi.MemberGrants.clone();
        let mut current = set::CreateStringSet(&gi.Members);
        gi.UpdatedAt = UTCNow();
        if replicated {
            gi.UpdatedAt = origin.clone();
        }
        for member in members {
            let mut at = gi.UpdatedAt.clone();
            let r = c.userRevocation(member);
            if replicated {
                if versioned {
                    at = grants.get(member).cloned().unwrap_or_default();
                    if at.After(&origin) {
                        return (gi, Err(anyhow::Error::new(RequestError::InvalidArgument)));
                    }
                } else if !r.RevokedBefore.IsZero() || r.Deleted || !gi.RevokedBefore.IsZero() {
                    // Legacy snapshots cannot prove a post-revocation grant.
                    continue;
                } else if current.Contains(member) {
                    continue;
                }
                if !c.groupMemberAllowed(member, &at, &gi.RevokedBefore) {
                    continue;
                }
            } else {
                if current.Contains(member) && c.groupMemberAllowed(member, &gi.MemberGrants.get(member).cloned().unwrap_or_default(), &gi.RevokedBefore) {
                    continue; // Editing the group is not reissuing every grant.
                }
                if !at.After(&gi.RevokedBefore) {
                    at = gi.RevokedBefore.Add(Duration::from_nanos(1));
                }
                if !at.After(&r.RevokedBefore) {
                    at = r.RevokedBefore.Add(Duration::from_nanos(1));
                }
                let prevGrant = gi.MemberGrants.get(member).cloned().unwrap_or_default();
                if !at.After(&prevGrant) {
                    at = prevGrant.Add(Duration::from_nanos(1));
                }
                if at.After(&gi.UpdatedAt) {
                    gi.UpdatedAt = at.clone();
                }
            }
            let u = match c.iamUsersMap.get(member) {
                None => return (gi, Err(anyhow::Error::new(IamError::NoSuchUser))),
                Some(u) => u,
            };
            if u.Credentials.IsTemp() || u.Credentials.IsServiceAccount() {
                return (gi, Err(anyhow::Error::new(IamError::IAMActionNotAllowed)));
            }
            let previous = gi.MemberGrants.get(member).cloned().unwrap_or_default();
            if previous.After(&at) {
                continue;
            }
            current.Add(member);
            gi.MemberGrants.insert(member.clone(), at);
        }
        gi.Members = current.ToSlice();
        gi.Members.sort();
        return (gi, Ok(()));
    }
}
