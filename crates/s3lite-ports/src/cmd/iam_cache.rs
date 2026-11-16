//! In-memory IAM cache (`iamCache`) with the operations over it that need no storage: the group membership maps, the
//! policy-mapping resolution (`policyDBGet`, `policyDBGetGroups`, `iamMappingLoader`) and the revision bookkeeping. It
//! lives next to `IAMStorageAPI` (whose `cacheLock` hands it out) and moved with its four inherent impl blocks as one
//! unit; the stores (object, etcd) and `IAMStoreSys` stay in the root crate.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use crate::s3_client::pkg::set;
use s3lite_ctx::Ctx;
use crate::vendor::errors;
use crate::vendor::time;
use crate::vendor::xsync;
use s3lite_auth::jwt;
use s3lite_types::reloc::iam::{
    iamRevisionIndex, iamStorageWatcher, statusDisabled, GroupInfo, IAMUserType, MappedPolicy, PolicyDoc, UserIdentity,
    UsersSysType,
};

// iamCache contains in-memory cache of IAM data.
pub struct iamCache {
    pub updatedAt: Timestamp,
    pub revisions: Option<Arc<iamRevisionIndex>>,

    // map of policy names to policy definitions
    pub iamPolicyDocsMap: HashMap<String, PolicyDoc>,

    // map of regular username to credentials
    pub iamUsersMap: HashMap<String, UserIdentity>,
    // map of regular username to policy names
    pub iamUserPolicyMap: Arc<xsync::MapOf<String, MappedPolicy>>,

    // STS accounts are loaded on demand and not via the periodic IAM reload.
    // map of STS access key to credentials
    pub iamSTSAccountsMap: HashMap<String, UserIdentity>,
    // map of STS access key to policy names
    pub iamSTSPolicyMap: Arc<xsync::MapOf<String, MappedPolicy>>,

    // map of group names to group info
    pub iamGroupsMap: HashMap<String, GroupInfo>,
    // map of user names to groups they are a member of
    pub iamUserGroupMemberships: HashMap<String, set::StringSet>,
    // map of group names to policy names
    pub iamGroupPolicyMap: Arc<xsync::MapOf<String, MappedPolicy>>,
}

pub fn newIamCache() -> iamCache {
    iamCache {
        updatedAt: Timestamp::default(),
        revisions: None,
        iamPolicyDocsMap: HashMap::new(),
        iamUsersMap: HashMap::new(),
        iamUserPolicyMap: Arc::new(xsync::NewMapOf::<String, MappedPolicy>()),
        iamSTSAccountsMap: HashMap::new(),
        iamSTSPolicyMap: Arc::new(xsync::NewMapOf::<String, MappedPolicy>()),
        iamGroupsMap: HashMap::new(),
        iamUserGroupMemberships: HashMap::new(),
        iamGroupPolicyMap: Arc::new(xsync::NewMapOf::<String, MappedPolicy>()),
    }
}

impl iamCache {
    // buildUserGroupMemberships - builds the memberships map. IMPORTANT:
    // Assumes that c.Lock is held by caller.
    pub fn buildUserGroupMemberships(&mut self) {
        let groups: Vec<(String, GroupInfo)> = self.iamGroupsMap.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (group, gi) in groups {
            self.updateGroupMembershipsMap(&group, Some(&gi));
        }
    }

    // updateGroupMembershipsMap - updates the memberships map for a
    // group. IMPORTANT: Assumes c.Lock() is held by caller.
    pub fn updateGroupMembershipsMap(&mut self, group: &str, gi: Option<&GroupInfo>) {
        let gi = match gi {
            None => return,
            Some(gi) => gi,
        };
        for member in &gi.Members {
            if !self.groupMemberAllowed(member, &gi.MemberGrants.get(member).cloned().unwrap_or_default(), &gi.RevokedBefore) {
                continue;
            }
            let v = self.iamUserGroupMemberships.get(member).cloned();
            let v = match v {
                None => set::CreateStringSet(vec![group.to_string()]),
                Some(mut v) => {
                    v.Add(group);
                    v
                }
            };
            self.iamUserGroupMemberships.insert(member.clone(), v);
        }
    }

    // removeGroupFromMembershipsMap - removes the group from every member
    // in the cache. IMPORTANT: Assumes c.Lock() is held by caller.
    pub fn removeGroupFromMembershipsMap(&mut self, group: &str) {
        let entries: Vec<(String, set::StringSet)> = self.iamUserGroupMemberships.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (member, mut groups) in entries {
            if !groups.Contains(group) {
                continue;
            }
            groups.Remove(group);
            self.iamUserGroupMemberships.insert(member, groups);
        }
    }
}

// iamMappingLoader is what policyDBGet and policyDBGetGroups need of the
// store: the identity backend in use and the loads of a mapping or a group
// the cache does not hold. *IAMStoreSys loads under the lock its caller
// holds; a caller that must not hold the cache lock across a storage read
// wraps it (see batchPolicySnapshot).
#[async_trait::async_trait]
pub trait iamMappingLoader: Send + Sync {
    fn getUsersSysType(&self) -> UsersSysType;
    async fn loadGroup(&self, ctx: &Ctx, group: &str, m: &mut HashMap<String, GroupInfo>) -> Result<()>;
    async fn loadMappedPolicy(&self, ctx: &Ctx, name: &str, userType: IAMUserType, isGroup: bool, m: &xsync::MapOf<String, MappedPolicy>) -> Result<()>;
}

impl iamCache {
    pub async fn policyDBGetGroups(&self, store: &dyn iamMappingLoader, userPolicyPresent: bool, groups: &[String]) -> Result<Vec<String>> {
        let mut policies: Vec<String> = Vec::new();
        for group in groups {
            if store.getUsersSysType() == SrvUsersSysType {
                let g = match self.iamGroupsMap.get(group) {
                    None => continue,
                    Some(g) => g,
                };

                // Group is disabled, so we return no policy - this
                // ensures the request is denied.
                if g.Status == statusDisabled {
                    continue;
                }
            }

            let (policy, ok) = self.cachedMappedPolicy(group, regUser, true);
            if !ok {
                continue;
            }

            policies.extend(policy.toSlice());
        }

        let found = policies.len() > 0;
        if found {
            return Ok(policies);
        }

        if userPolicyPresent {
            // if user mapping present and no group policies found
            // rely on user policy for access, instead of fallback.
            return Ok(Vec::new());
        }

        // no mappings found, fallback for all groups.
        // load like 10 groups at a time.
        use futures::StreamExt;
        let this = self;
        let results: Vec<Result<Vec<String>>> = futures::stream::iter(0..groups.len()).map(move |index| async move {
            let err = store.loadMappedPolicy(&Ctx::background(), &groups[index], regUser, true, &this.iamGroupPolicyMap).await;
            if let Err(e) = &err {
                if !s3lite_errkit::has(e, &IamError::NoSuchPolicy) {
                    return err.map(|_| Vec::new());
                }
            }
            if let Err(e) = &err {
                if s3lite_errkit::has(e, &IamError::NoSuchPolicy) {
                    return Ok(Vec::new());
                }
            }
            let (policy, _) = this.cachedMappedPolicy(&groups[index], regUser, true);
            Ok(policy.toSlice())
        }).buffered(10).collect().await;
        let mut errs: Vec<Option<Error>> = Vec::new();
        for r in results {
            match r {
                Ok(v) => policies.extend(v),
                Err(e) => errs.push(Some(e)),
            }
        }
        let err = errors::Join(errs);
        match err {
            Some(e) => Err(e),
            None => Ok(policies),
        }
    }

    // policyDBGet - lower-level helper; does not take locks.
    //
    // If a group is passed, it returns policies associated with the group.
    //
    // If a user is passed, it returns policies of the user along with any groups
    // that the server knows the user is a member of.
    //
    // In LDAP users mode, the server does not store any group membership
    // information in IAM (i.e sys.iam*Map) - this info is stored only in the STS
    // generated credentials. Thus we skip looking up group memberships, user map,
    // and group map and check the appropriate policy maps directly.
    pub async fn policyDBGet(&self, store: &dyn iamMappingLoader, name: &str, isGroup: bool, policyPresent: bool) -> Result<(Vec<String>, Timestamp)> {
        if isGroup {
            if store.getUsersSysType() == SrvUsersSysType {
                let mut g = self.iamGroupsMap.get(name).cloned();
                if g.is_none() {
                    // Go loads straight into c.iamGroupsMap here, while only holding the read lock. The cache is
                    // shared (immutable) under the read lock, so the group is loaded into a scratch map instead and
                    // is not memoized; the next cache reload picks it up.
                    let mut loaded: HashMap<String, GroupInfo> = HashMap::new();
                    store.loadGroup(&Ctx::background(), name, &mut loaded).await?;
                    g = loaded.get(name).cloned();
                    if g.is_none() {
                        return Err(anyhow::Error::new(IamError::NoSuchGroup));
                    }
                }

                // Group is disabled, so we return no policy - this
                // ensures the request is denied.
                if g.unwrap().Status == statusDisabled {
                    return Ok((Vec::new(), Timestamp::default()));
                }
            }

            let (mut policy, ok) = self.cachedMappedPolicy(name, regUser, true);
            if ok {
                return Ok((policy.toSlice(), policy.UpdatedAt.clone()));
            }
            if !policyPresent {
                if let Err(err) = store.loadMappedPolicy(&Ctx::background(), name, regUser, true, &self.iamGroupPolicyMap).await {
                    if !s3lite_errkit::has(&err, &IamError::NoSuchPolicy) {
                        return Err(err);
                    }
                }
                (policy, _) = self.cachedMappedPolicy(name, regUser, true);
                return Ok((policy.toSlice(), policy.UpdatedAt.clone()));
            }
            return Ok((Vec::new(), Timestamp::default()));
        }

        // returned policy could be empty, we use set to de-duplicate.
        let mut policies: set::StringSet;
        let updatedAt: Timestamp;

        if store.getUsersSysType() == LDAPUsersSysType {
            // For LDAP policy mapping is part of STS users, we only need to lookup
            // those mappings.
            let (mut mp, ok) = self.cachedMappedPolicy(name, stsUser, false);
            if !ok {
                // Attempt to load parent user mapping for STS accounts
                if let Err(err) = store.loadMappedPolicy(&Ctx::background(), name, stsUser, false, &self.iamSTSPolicyMap).await {
                    if !s3lite_errkit::has(&err, &IamError::NoSuchPolicy) {
                        return Err(err);
                    }
                }
                (mp, _) = self.cachedMappedPolicy(name, stsUser, false);
            }
            if !self.mappingAllowed(&getMappedPolicyPath(name, stsUser, false), &mp) {
                mp = MappedPolicy::default();
            }
            policies = set::CreateStringSet(mp.toSlice());
            updatedAt = mp.UpdatedAt.clone();
        } else {
            // When looking for a user's policies, we also check if the user
            // and the groups they are member of are enabled.
            let u = self.iamUsersMap.get(name).cloned();
            let ok = u.is_some();
            let u = u.unwrap_or_default();
            if ok {
                if !u.Credentials.IsValid() {
                    return Ok((Vec::new(), Timestamp::default()));
                }
            }

            // For internal IDP regular/service account user accounts, the policy
            // mapping is iamUserPolicyMap. For STS accounts, the parent user would be
            // passed here and we lookup the mapping in iamSTSPolicyMap.
            let (mut mp, mut ok) = self.cachedMappedPolicy(name, regUser, false);
            if !ok {
                if let Err(err) = store.loadMappedPolicy(&Ctx::background(), name, regUser, false, &self.iamUserPolicyMap).await {
                    if !s3lite_errkit::has(&err, &IamError::NoSuchPolicy) {
                        return Err(err);
                    }
                }
                (mp, ok) = self.cachedMappedPolicy(name, regUser, false);
                if !ok {
                    // Since user "name" could be a parent user of an STS account, we look up
                    // mappings for those too.
                    (mp, ok) = self.cachedMappedPolicy(name, stsUser, false);
                    if !ok {
                        // Attempt to load parent user mapping for STS accounts
                        if let Err(err) = store.loadMappedPolicy(&Ctx::background(), name, stsUser, false, &self.iamSTSPolicyMap).await {
                            if !s3lite_errkit::has(&err, &IamError::NoSuchPolicy) {
                                return Err(err);
                            }
                        }
                        (mp, _) = self.cachedMappedPolicy(name, stsUser, false);
                    }
                }
            }
            policies = set::CreateStringSet(mp.toSlice());

            for group in &u.Credentials.Groups {
                if let Some(g) = self.iamGroupsMap.get(group) {
                    // Group is disabled, so we return no policy - this
                    // ensures the request is denied.
                    if g.Status == statusDisabled {
                        return Ok((Vec::new(), Timestamp::default()));
                    }
                }

                let (mut policy, ok) = self.cachedMappedPolicy(group, regUser, true);
                if !ok {
                    if let Err(err) = store.loadMappedPolicy(&Ctx::background(), group, regUser, true, &self.iamGroupPolicyMap).await {
                        if !s3lite_errkit::has(&err, &IamError::NoSuchPolicy) {
                            return Err(err);
                        }
                    }
                    (policy, _) = self.cachedMappedPolicy(group, regUser, true);
                }

                for p in policy.toSlice() {
                    policies.Add(&p);
                }
            }
            updatedAt = mp.UpdatedAt.clone();
        }

        for group in self.effectiveUserGroups(name) {
            if store.getUsersSysType() == SrvUsersSysType {
                if let Some(g) = self.iamGroupsMap.get(&group) {
                    // Group is disabled, so we return no policy - this
                    // ensures the request is denied.
                    if g.Status == statusDisabled {
                        return Ok((Vec::new(), Timestamp::default()));
                    }
                }
            }

            let (mut policy, ok) = self.cachedMappedPolicy(&group, regUser, true);
            if !ok {
                if let Err(err) = store.loadMappedPolicy(&Ctx::background(), &group, regUser, true, &self.iamGroupPolicyMap).await {
                    if !s3lite_errkit::has(&err, &IamError::NoSuchPolicy) {
                        return Err(err);
                    }
                }
                (policy, _) = self.cachedMappedPolicy(&group, regUser, true);
            }

            for p in policy.toSlice() {
                policies.Add(&p);
            }
        }

        Ok((policies.ToSlice(), updatedAt))
    }

    // `extractJWTClaims` reads the site replication state of the process, so the caller hands it in.
    pub fn updateUserWithClaims(&mut self, key: &str, u: UserIdentity, extractJWTClaims: &dyn Fn(&UserIdentity) -> Result<jwt::MapClaims>) -> Result<()> {
        let mut u = u;
        if u.Credentials.SessionToken != "" {
            let jwtClaims = extractJWTClaims(&u)?;
            u.Credentials.Claims = jwtClaims.Map().into_iter().collect();
        }
        if u.Credentials.IsTemp() && !u.Credentials.IsServiceAccount() {
            self.iamSTSAccountsMap.insert(key.to_string(), u);
        } else {
            self.iamUsersMap.insert(key.to_string(), u);
        }
        self.updatedAt = Timestamp::now();
        Ok(())
    }
}

/// Context value: the member grants a group record is merged with.
#[derive(Default, Clone)]
pub struct iamGroupGrants(pub HashMap<String, Timestamp>);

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
            if r.RevokedBefore.is_after(&gi.RevokedBefore) {
                gi.RevokedBefore = r.RevokedBefore.clone();
            }
            if ok && !r.Deleted && c.groupMemberAllowed(user, &gi.MemberGrants.get(user).cloned().unwrap_or_default(), &gi.RevokedBefore) {
                groups.push(group);
            }
        }
        return groups;
    }

    pub fn addGroupMembers(&self, ctx: &Ctx, mut gi: GroupInfo, members: &[String]) -> (GroupInfo, Result<()>) {
        let c = self;
        let grantsOpt = ctx.value::<iamGroupGrants>().map(|v| v.0);
        let versioned = grantsOpt.is_some();
        let grants = grantsOpt.unwrap_or_default();
        if let Some(boundary) = ctx.value::<iamRecordBoundary>().map(|v| v.0) {
            if boundary.is_after(&gi.RevokedBefore) {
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
                    if at.is_after(&origin) {
                        return (gi, Err(anyhow::Error::new(RequestError::InvalidArgument)));
                    }
                } else if !r.RevokedBefore.is_zero() || r.Deleted || !gi.RevokedBefore.is_zero() {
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
                if !at.is_after(&gi.RevokedBefore) {
                    at = gi.RevokedBefore.Add(Duration::from_nanos(1));
                }
                if !at.is_after(&r.RevokedBefore) {
                    at = r.RevokedBefore.Add(Duration::from_nanos(1));
                }
                let prevGrant = gi.MemberGrants.get(member).cloned().unwrap_or_default();
                if !at.is_after(&prevGrant) {
                    at = prevGrant.Add(Duration::from_nanos(1));
                }
                if at.is_after(&gi.UpdatedAt) {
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
            if previous.is_after(&at) {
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

impl iamCache {
    pub fn userRevocation(&self, user: &str) -> iamRevision {
        let c = self;
        let mut r = match &c.revisions {
            Some(rev) => rev.parentRevision(user),
            None => iamRevision::default(), // nil *iamRevisionIndex
        };
        if let Some(u) = c.iamUsersMap.get(user) {
            if u.RevokedBefore.is_after(&r.RevokedBefore) {
                r.RevokedBefore = u.RevokedBefore.clone();
            }
        }
        return r;
    }

    // mappingAllowed asks the revision index whether a policy mapping survives the persisted deletions and revocation
    // boundaries. Go calls the method on the possibly nil `*iamRevisionIndex`, which then answers from the mapping alone
    // (nothing is revoked or deleted in an index that does not exist); a cache that was not loaded through a store has no
    // index yet and must not panic on a lookup.
    pub fn mappingAllowed(&self, path: &str, mp: &MappedPolicy) -> bool {
        match &self.revisions {
            Some(rev) => rev.mappingAllowed(path, mp),
            None => !mp.Deleted,
        }
    }

    pub fn groupMemberAllowed(&self, member: &str, grantedAt: &Timestamp, groupBoundary: &Timestamp) -> bool {
        let c = self;
        let r = c.userRevocation(member);
        return !r.Deleted && (r.RevokedBefore.is_zero() || grantedAt.is_after(&r.RevokedBefore)) && (groupBoundary.is_zero() || grantedAt.is_after(groupBoundary));
    }
}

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
        if !ok || !c.mappingAllowed(&getMappedPolicyPath(name, userType, isGroup), &mp) {
            return (MappedPolicy::default(), false);
        }
        return (mp, true);
    }
}

/// Context value: records older than this boundary are revoked on apply.
#[derive(Clone)]
pub struct iamRecordBoundary(pub Timestamp);

/// Context value: the replication time of the IAM item being applied.
#[derive(Clone)]
pub struct iamReplicationAt(pub Timestamp);

pub fn iamReplicationTime(ctx: &Ctx) -> (Timestamp, bool) {
    match ctx.value::<iamReplicationAt>().map(|v| v.0) {
        Some(at) => (at, true),
        None => (Timestamp::default(), false),
    }
}
