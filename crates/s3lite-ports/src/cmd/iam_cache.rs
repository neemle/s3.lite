//! In-memory IAM cache (`iamCache`) with the operations over it that need no storage: the group membership maps, the
//! policy-mapping resolution (`policyDBGet`, `policyDBGetGroups`, `iamMappingLoader`) and the revision bookkeeping. It
//! lives next to `IAMStorageAPI` (whose `cacheLock` hands it out) and moved with its four inherent impl blocks as one
//! unit; the stores (object, etcd) and `IAMStoreSys` stay in the root crate.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use crate::s3_client::pkg::set;
use s3lite_ctx::Ctx;
use s3lite_auth::jwt;
use s3lite_types::reloc::iam::{
    iamRevisionIndex, iamStorageWatcher, statusDisabled, GroupInfo, IAMUserType, MappedPolicy, MappedPolicyMap, PolicyDoc, UserIdentity,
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
    pub iamUserPolicyMap: Arc<MappedPolicyMap>,

    // STS accounts are loaded on demand and not via the periodic IAM reload.
    // map of STS access key to credentials
    pub iamSTSAccountsMap: HashMap<String, UserIdentity>,
    // map of STS access key to policy names
    pub iamSTSPolicyMap: Arc<MappedPolicyMap>,

    // map of group names to group info
    pub iamGroupsMap: HashMap<String, GroupInfo>,
    // map of user names to groups they are a member of
    pub iamUserGroupMemberships: HashMap<String, set::StringSet>,
    // map of group names to policy names
    pub iamGroupPolicyMap: Arc<MappedPolicyMap>,
}

pub fn newIamCache() -> iamCache {
    iamCache {
        updatedAt: Timestamp::default(),
        revisions: None,
        iamPolicyDocsMap: HashMap::new(),
        iamUsersMap: HashMap::new(),
        iamUserPolicyMap: Arc::new(MappedPolicyMap::new()),
        iamSTSAccountsMap: HashMap::new(),
        iamSTSPolicyMap: Arc::new(MappedPolicyMap::new()),
        iamGroupsMap: HashMap::new(),
        iamUserGroupMemberships: HashMap::new(),
        iamGroupPolicyMap: Arc::new(MappedPolicyMap::new()),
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
        let Some(gi) = gi else { return };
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
    async fn loadMappedPolicy(&self, ctx: &Ctx, name: &str, userType: IAMUserType, isGroup: bool, m: &MappedPolicyMap) -> Result<()>;
}

// joinGroupPolicies - the policies of every group, or the joined errors of the groups that failed to load.
fn joinGroupPolicies(mut policies: Vec<String>, results: Vec<Result<Vec<String>>>) -> Result<Vec<String>> {
    let mut errs: Vec<Option<Error>> = Vec::new();
    for r in results {
        match r {
            Ok(v) => policies.extend(v),
            Err(e) => errs.push(Some(e)),
        }
    }
    match s3lite_errkit::ErrorSet::join(errs) {
        Some(e) => Err(e),
        None => Ok(policies),
    }
}

impl iamCache {
    pub async fn policyDBGetGroups(&self, store: &dyn iamMappingLoader, userPolicyPresent: bool, groups: &[String]) -> Result<Vec<String>> {
        let policies = self.cachedGroupPolicies(store, groups);
        if !policies.is_empty() {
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
        let results: Vec<Result<Vec<String>>> = futures::stream::iter(0..groups.len())
            .map(move |index| async move { this.loadedGroupPolicy(store, &groups[index]).await })
            .buffered(10)
            .collect()
            .await;
        joinGroupPolicies(policies, results)
    }

    // cachedGroupPolicies - the policies of the groups the cache holds a mapping of. In the internal IDP mode a
    // group the cache does not know, or a disabled group, contributes no policy - this ensures the request is denied.
    fn cachedGroupPolicies(&self, store: &dyn iamMappingLoader, groups: &[String]) -> Vec<String> {
        let internalIDP = store.getUsersSysType() == SrvUsersSysType;
        let mut policies: Vec<String> = Vec::new();
        for group in groups {
            if internalIDP && self.iamGroupsMap.get(group).is_none_or(|g| g.Status == statusDisabled) {
                continue;
            }

            let (policy, ok) = self.cachedMappedPolicy(group, regUser, true);
            if ok {
                policies.extend(policy.toSlice());
            }
        }
        policies
    }

    // loadedGroupPolicy - loads the mapping of a group from the store and returns the policies of it; a group
    // without a mapping has no policies.
    async fn loadedGroupPolicy(&self, store: &dyn iamMappingLoader, group: &str) -> Result<Vec<String>> {
        match store.loadMappedPolicy(&Ctx::background(), group, regUser, true, &self.iamGroupPolicyMap).await {
            Err(e) if s3lite_errkit::has(&e, &IamError::NoSuchPolicy) => Ok(Vec::new()),
            Err(e) => Err(e),
            Ok(()) => Ok(self.cachedMappedPolicy(group, regUser, true).0.toSlice()),
        }
    }

    // loadMissingMappedPolicy - loads the mapping of `name` from the store into the cache map of its kind;
    // a name without a mapping is not an error.
    async fn loadMissingMappedPolicy(&self, store: &dyn iamMappingLoader, name: &str, userType: IAMUserType, isGroup: bool) -> Result<()> {
        let m = if isGroup {
            &self.iamGroupPolicyMap
        } else if userType == stsUser {
            &self.iamSTSPolicyMap
        } else {
            &self.iamUserPolicyMap
        };
        match store.loadMappedPolicy(&Ctx::background(), name, userType, isGroup, m).await {
            Err(err) if !s3lite_errkit::has(&err, &IamError::NoSuchPolicy) => Err(err),
            _ => Ok(()),
        }
    }

    // cachedOrLoadedMappedPolicy - the cached mapping of `name`; when the cache holds none it is loaded from the store.
    async fn cachedOrLoadedMappedPolicy(&self, store: &dyn iamMappingLoader, name: &str, userType: IAMUserType, isGroup: bool) -> Result<(MappedPolicy, bool)> {
        let (policy, ok) = self.cachedMappedPolicy(name, userType, isGroup);
        if ok {
            return Ok((policy, ok));
        }
        self.loadMissingMappedPolicy(store, name, userType, isGroup).await?;
        Ok(self.cachedMappedPolicy(name, userType, isGroup))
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
            return self.groupPolicyDBGet(store, name, policyPresent).await;
        }

        let found = if store.getUsersSysType() == LDAPUsersSysType {
            Some(self.ldapUserPolicies(store, name).await?)
        } else {
            self.internalUserPolicies(store, name).await?
        };
        // returned policy could be empty, we use set to de-duplicate.
        let Some((mut policies, updatedAt)) = found else {
            return Ok((Vec::new(), Timestamp::default()));
        };

        for group in self.effectiveUserGroups(name) {
            if store.getUsersSysType() == SrvUsersSysType && self.groupDisabled(&group) {
                return Ok((Vec::new(), Timestamp::default()));
            }
            let (policy, _) = self.cachedOrLoadedMappedPolicy(store, &group, regUser, true).await?;
            for p in policy.toSlice() {
                policies.Add(&p);
            }
        }

        Ok((policies.ToSlice(), updatedAt))
    }

    // groupDisabled - a disabled group returns no policy, this ensures the request is denied.
    fn groupDisabled(&self, group: &str) -> bool {
        self.iamGroupsMap.get(group).is_some_and(|g| g.Status == statusDisabled)
    }

    // groupPolicyDBGet - policyDBGet of a group.
    async fn groupPolicyDBGet(&self, store: &dyn iamMappingLoader, name: &str, policyPresent: bool) -> Result<(Vec<String>, Timestamp)> {
        if store.getUsersSysType() == SrvUsersSysType && self.groupDisabledOrLoad(store, name).await? {
            return Ok((Vec::new(), Timestamp::default()));
        }

        let (mut policy, ok) = self.cachedMappedPolicy(name, regUser, true);
        if ok {
            return Ok((policy.toSlice(), policy.UpdatedAt.clone()));
        }
        if !policyPresent {
            self.loadMissingMappedPolicy(store, name, regUser, true).await?;
            (policy, _) = self.cachedMappedPolicy(name, regUser, true);
            return Ok((policy.toSlice(), policy.UpdatedAt.clone()));
        }
        Ok((Vec::new(), Timestamp::default()))
    }

    // groupDisabledOrLoad - whether the group is disabled; a group the cache does not hold is loaded from the store.
    async fn groupDisabledOrLoad(&self, store: &dyn iamMappingLoader, name: &str) -> Result<bool> {
        if let Some(g) = self.iamGroupsMap.get(name) {
            return Ok(g.Status == statusDisabled);
        }
        // Go loads straight into c.iamGroupsMap here, while only holding the read lock. The cache is
        // shared (immutable) under the read lock, so the group is loaded into a scratch map instead and
        // is not memoized; the next cache reload picks it up.
        let mut loaded: HashMap<String, GroupInfo> = HashMap::new();
        store.loadGroup(&Ctx::background(), name, &mut loaded).await?;
        let g = loaded.get(name).ok_or_else(|| anyhow::Error::new(IamError::NoSuchGroup))?;
        Ok(g.Status == statusDisabled)
    }

    // ldapUserPolicies - the policies and the update time of an LDAP user. For LDAP policy mapping is part of STS
    // users, we only need to lookup those mappings.
    async fn ldapUserPolicies(&self, store: &dyn iamMappingLoader, name: &str) -> Result<(set::StringSet, Timestamp)> {
        // Attempt to load parent user mapping for STS accounts
        let (mut mp, _) = self.cachedOrLoadedMappedPolicy(store, name, stsUser, false).await?;
        if !self.mappingAllowed(&getMappedPolicyPath(name, stsUser, false), &mp) {
            mp = MappedPolicy::default();
        }
        Ok((set::CreateStringSet(mp.toSlice()), mp.UpdatedAt.clone()))
    }

    // internalUserPolicies - the policies and the update time of an internal IDP user; `None` when the user is not
    // valid or one of its groups is disabled: the request is denied. When looking for a user's policies, we also
    // check if the user and the groups they are member of are enabled.
    async fn internalUserPolicies(&self, store: &dyn iamMappingLoader, name: &str) -> Result<Option<(set::StringSet, Timestamp)>> {
        let u = self.iamUsersMap.get(name).cloned();
        if u.as_ref().is_some_and(|u| !u.Credentials.IsValid()) {
            return Ok(None);
        }
        let u = u.unwrap_or_default();

        let mp = self.internalUserMapping(store, name).await?;
        let mut policies = set::CreateStringSet(mp.toSlice());

        for group in &u.Credentials.Groups {
            if self.groupDisabled(group) {
                return Ok(None);
            }
            let (policy, _) = self.cachedOrLoadedMappedPolicy(store, group, regUser, true).await?;
            for p in policy.toSlice() {
                policies.Add(&p);
            }
        }
        Ok(Some((policies, mp.UpdatedAt.clone())))
    }

    // internalUserMapping - for internal IDP regular/service account user accounts, the policy
    // mapping is iamUserPolicyMap. For STS accounts, the parent user would be
    // passed here and we lookup the mapping in iamSTSPolicyMap.
    async fn internalUserMapping(&self, store: &dyn iamMappingLoader, name: &str) -> Result<MappedPolicy> {
        let (mp, ok) = self.cachedOrLoadedMappedPolicy(store, name, regUser, false).await?;
        if ok {
            return Ok(mp);
        }
        // Since user "name" could be a parent user of an STS account, we look up
        // mappings for those too.
        let (mp, _) = self.cachedOrLoadedMappedPolicy(store, name, stsUser, false).await?;
        Ok(mp)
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

// memberGrantMode - how the members of a group record are granted: by an edit of the group, or by the replication of
// a record of `origin` (`grants` are the member grants of a versioned record).
struct memberGrantMode {
    origin: Timestamp,
    replicated: bool,
    grants: Option<HashMap<String, Timestamp>>,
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
        members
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
        groups
    }

    pub fn addGroupMembers(&self, ctx: &Ctx, mut gi: GroupInfo, members: &[String]) -> (GroupInfo, Result<()>) {
        let grants = ctx.value::<iamGroupGrants>().map(|v| v.0);
        if let Some(boundary) = ctx.value::<iamRecordBoundary>().map(|v| v.0)
            && boundary.is_after(&gi.RevokedBefore) {
                gi.RevokedBefore = boundary;
            }
        let (origin, replicated) = iamReplicationTime(ctx);
        gi.UpdatedAt = UTCNow();
        if replicated {
            gi.UpdatedAt = origin.clone();
        }
        let grant = memberGrantMode { origin, replicated, grants };
        let res = self.mergeGroupMembers(&mut gi, members, &grant);
        (gi, res)
    }

    // mergeGroupMembers - adds the members to the group record, each one with the time of its grant.
    fn mergeGroupMembers(&self, gi: &mut GroupInfo, members: &[String], grant: &memberGrantMode) -> Result<()> {
        let mut current = set::CreateStringSet(&gi.Members);
        for member in members {
            let at = if grant.replicated {
                self.replicatedGrantTime(gi, &current, member, grant)?
            } else {
                self.localGrantTime(gi, &current, member)
            };
            let Some(at) = at else { continue };
            self.checkGroupMemberUser(member)?;
            let previous = gi.MemberGrants.get(member).cloned().unwrap_or_default();
            if previous.is_after(&at) {
                continue;
            }
            current.Add(member);
            gi.MemberGrants.insert(member.clone(), at);
        }
        gi.Members = current.ToSlice();
        gi.Members.sort();
        Ok(())
    }

    // replicatedGrantTime - the grant time of a member of a replicated group record; `None` when the member is not granted.
    fn replicatedGrantTime(&self, gi: &GroupInfo, current: &set::StringSet, member: &str, grant: &memberGrantMode) -> Result<Option<Timestamp>> {
        let r = self.userRevocation(member);
        let at = match &grant.grants {
            Some(grants) => {
                let at = grants.get(member).cloned().unwrap_or_default();
                if at.is_after(&grant.origin) {
                    return Err(anyhow::Error::new(RequestError::InvalidArgument));
                }
                at
            }
            // Legacy snapshots cannot prove a post-revocation grant.
            None if !r.RevokedBefore.is_zero() || r.Deleted || !gi.RevokedBefore.is_zero() => return Ok(None),
            None if current.Contains(member) => return Ok(None),
            None => gi.UpdatedAt.clone(),
        };
        Ok(self.groupMemberAllowed(member, &at, &gi.RevokedBefore).then_some(at))
    }

    // localGrantTime - the grant time of a member added by an edit of the group; `None` when the member keeps its grant.
    fn localGrantTime(&self, gi: &mut GroupInfo, current: &set::StringSet, member: &str) -> Option<Timestamp> {
        let r = self.userRevocation(member);
        let prevGrant = gi.MemberGrants.get(member).cloned().unwrap_or_default();
        if current.Contains(member) && self.groupMemberAllowed(member, &prevGrant, &gi.RevokedBefore) {
            return None; // Editing the group is not reissuing every grant.
        }
        let mut at = gi.UpdatedAt.clone();
        for boundary in [gi.RevokedBefore, r.RevokedBefore, prevGrant] {
            if !at.is_after(&boundary) {
                at = boundary + Duration::from_nanos(1);
            }
        }
        if at.is_after(&gi.UpdatedAt) {
            gi.UpdatedAt = at.clone();
        }
        Some(at)
    }

    // checkGroupMemberUser - only a regular user that exists can be a member of a group.
    fn checkGroupMemberUser(&self, member: &str) -> Result<()> {
        let Some(u) = self.iamUsersMap.get(member) else {
            return Err(anyhow::Error::new(IamError::NoSuchUser));
        };
        if u.Credentials.IsTemp() || u.Credentials.IsServiceAccount() {
            return Err(anyhow::Error::new(IamError::IAMActionNotAllowed));
        }
        Ok(())
    }
}

impl iamCache {
    /// A temporary (STS) credential of a disabled internal user is dead as long as the user is disabled; its parent can be
    /// absent from the map (LDAP, OpenID, deleted: the revision index covers those), which is not a disabled parent.
    pub fn parentDisabled(&self, cred: &s3lite_auth::auth::Credentials) -> bool {
        cred.IsTemp()
            && !cred.IsServiceAccount()
            && self.iamUsersMap.get(&cred.ParentUser).is_some_and(|p| p.Credentials.Status == s3lite_auth::auth::AccountOff)
    }

    pub fn userRevocation(&self, user: &str) -> iamRevision {
        let c = self;
        let mut r = match &c.revisions {
            Some(rev) => rev.parentRevision(user),
            None => iamRevision::default(), // nil *iamRevisionIndex
        };
        if let Some(u) = c.iamUsersMap.get(user)
            && u.RevokedBefore.is_after(&r.RevokedBefore) {
                r.RevokedBefore = u.RevokedBefore.clone();
            }
        r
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
        !r.Deleted && (r.RevokedBefore.is_zero() || grantedAt.is_after(&r.RevokedBefore)) && (groupBoundary.is_zero() || grantedAt.is_after(groupBoundary))
    }
}

impl iamCache {
    // Apply the persisted commit boundary even before dependent cache cleanup has
    // completed. The map namespace is part of the authorization record's identity.
    pub fn cachedMappedPolicy(&self, name: &str, userType: IAMUserType, isGroup: bool) -> (MappedPolicy, bool) {
        let c = self;
        let policies = if isGroup {
            &c.iamGroupPolicyMap
        } else if userType == stsUser {
            &c.iamSTSPolicyMap
        } else {
            &c.iamUserPolicyMap
        };
        match policies.get(name).map(|r| r.value().clone()) {
            Some(mp) if c.mappingAllowed(&getMappedPolicyPath(name, userType, isGroup), &mp) => (mp, true),
            _ => (MappedPolicy::default(), false),
        }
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
