//! In-memory IAM cache (`iamCache`) with the operations over it that need no storage: the group membership maps, the
//! policy-mapping resolution (`policyDBGet`, `policyDBGetGroups`, `iamMappingLoader`) and the revision bookkeeping. It
//! lives next to `IAMStorageAPI` (whose `cacheLock` hands it out) and moved with its four inherent impl blocks as one
//! unit; the stores (object, etcd) and `the IAM store` stay in the root crate.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use anyhow::anyhow;
use async_trait::async_trait;
use crate::cmd::iam_cache;
use crate::ports::tier::WarmBackend;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_policy::domain::policy;
use s3lite_types::domain::types::typed_errors::{IamError, RequestError};
use s3lite_types::prelude::{Error, Result};
use s3lite_types::reloc::iam::{
    IamRevision, LDAP_USERS_SYS_TYPE, REG_USER, SRV_USERS_SYS_TYPE, STS_USER, get_group_info_path,
    get_mapped_policy_path,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::s3_client::pkg::set;
use s3lite_ctx::Ctx;
use s3lite_auth::jwt;
use crate::ports::iam::MappedPolicyKey;
use s3lite_types::reloc::iam::{
    IamRevisionIndex, STATUS_DISABLED, GroupInfo, IAMUserType, MappedPolicy, MappedPolicyMap, PolicyDoc, UserIdentity,
    UsersSysType,
};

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

pub fn new_iam_cache() -> IamCache {
    IamCache {
        updated_at: Timestamp::default(),
        revisions: None,
        iam_policy_docs_map: HashMap::new(),
        iam_users_map: HashMap::new(),
        iam_user_policy_map: Arc::new(MappedPolicyMap::new()),
        iam_sts_accounts_map: HashMap::new(),
        iam_sts_policy_map: Arc::new(MappedPolicyMap::new()),
        iam_groups_map: HashMap::new(),
        iam_user_group_memberships: HashMap::new(),
        iam_group_policy_map: Arc::new(MappedPolicyMap::new()),
    }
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

// iamMappingLoader is what policyDBGet and policyDBGetGroups need of the
// store: the identity backend in use and the loads of a mapping or a group
// the cache does not hold. *the IAM store loads under the lock its caller
// holds; a caller that must not hold the cache lock across a storage read
// wraps it (see batchPolicySnapshot).
#[async_trait::async_trait]
pub trait IamMappingLoader: Send + Sync {
    fn get_users_sys_type(&self) -> UsersSysType;
    async fn load_group(&self, ctx: &Ctx, group: &str, map: &mut HashMap<String, GroupInfo>) -> Result<()>;
    async fn load_mapped_policy(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap) -> Result<()>;
}

// joinGroupPolicies - the policies of every group, or the joined errors of the groups that failed to load.
fn join_group_policies(mut policies: Vec<String>, results: Vec<Result<Vec<String>>>) -> Result<Vec<String>> {
    let mut errs: Vec<Option<Error>> = Vec::new();
    for result in results {
        match result {
            Ok(value) => policies.extend(value),
            Err(error) => errs.push(Some(error)),
        }
    }
    match s3lite_errkit::ErrorSet::join(errs) {
        Some(error) => Err(error),
        None => Ok(policies),
    }
}

impl IamCache {
    pub async fn policy_db_get_groups(&self, store: &dyn IamMappingLoader, user_policy_present: bool, groups: &[String]) -> Result<Vec<String>> {
        let policies = self.cached_group_policies(store, groups);
        if !policies.is_empty() {
            return Ok(policies);
        }

        if user_policy_present {
            // if user mapping present and no group policies found
            // rely on user policy for access, instead of fallback.
            return Ok(Vec::new());
        }

        // no mappings found, fallback for all groups.
        // load like 10 groups at a time.
        use futures::StreamExt;
        let this = self;
        let results: Vec<Result<Vec<String>>> = futures::stream::iter(0..groups.len())
            .map(move |index| async move { this.loaded_group_policy(store, &groups[index]).await })
            .buffered(10)
            .collect()
            .await;
        join_group_policies(policies, results)
    }

    // cachedGroupPolicies - the policies of the groups the cache holds a mapping of. In the internal IDP mode a
    // group the cache does not know, or a disabled group, contributes no policy - this ensures the request is denied.
    fn cached_group_policies(&self, store: &dyn IamMappingLoader, groups: &[String]) -> Vec<String> {
        let internal_idp = store.get_users_sys_type() == SRV_USERS_SYS_TYPE;
        let mut policies: Vec<String> = Vec::new();
        for group in groups {
            if internal_idp && self.iam_groups_map.get(group).is_none_or(|group_info| group_info.status == STATUS_DISABLED) {
                continue;
            }

            let (policy, ok) = self.cached_mapped_policy(group, REG_USER, true);
            if ok {
                policies.extend(policy.to_slice());
            }
        }
        policies
    }

    // loadedGroupPolicy - loads the mapping of a group from the store and returns the policies of it; a group
    // without a mapping has no policies.
    async fn loaded_group_policy(&self, store: &dyn IamMappingLoader, group: &str) -> Result<Vec<String>> {
        match store.load_mapped_policy(&Ctx::background(), MappedPolicyKey { name: group, user_type: REG_USER, is_group: true }, &self.iam_group_policy_map).await {
            Err(error) if s3lite_errkit::has(&error, &IamError::NoSuchPolicy) => Ok(Vec::new()),
            Err(error) => Err(error),
            Ok(()) => Ok(self.cached_mapped_policy(group, REG_USER, true).0.to_slice()),
        }
    }

    // loadMissingMappedPolicy - loads the mapping of `name` from the store into the cache map of its kind;
    // a name without a mapping is not an error.
    async fn load_missing_mapped_policy(&self, store: &dyn IamMappingLoader, name: &str, user_type: IAMUserType, is_group: bool) -> Result<()> {
        let mapping = if is_group {
            &self.iam_group_policy_map
        } else if user_type == STS_USER {
            &self.iam_sts_policy_map
        } else {
            &self.iam_user_policy_map
        };
        match store.load_mapped_policy(&Ctx::background(), MappedPolicyKey { name, user_type, is_group }, mapping).await {
            Err(error) if !s3lite_errkit::has(&error, &IamError::NoSuchPolicy) => Err(error),
            _ => Ok(()),
        }
    }

    // cachedOrLoadedMappedPolicy - the cached mapping of `name`; when the cache holds none it is loaded from the store.
    async fn cached_or_loaded_mapped_policy(&self, store: &dyn IamMappingLoader, name: &str, user_type: IAMUserType, is_group: bool) -> Result<(MappedPolicy, bool)> {
        let (policy, ok) = self.cached_mapped_policy(name, user_type, is_group);
        if ok {
            return Ok((policy, ok));
        }
        self.load_missing_mapped_policy(store, name, user_type, is_group).await?;
        Ok(self.cached_mapped_policy(name, user_type, is_group))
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
    pub async fn policy_db_get(&self, store: &dyn IamMappingLoader, name: &str, is_group: bool, policy_present: bool) -> Result<(Vec<String>, Timestamp)> {
        if is_group {
            return self.group_policy_db_get(store, name, policy_present).await;
        }

        let found = if store.get_users_sys_type() == LDAP_USERS_SYS_TYPE {
            Some(self.ldap_user_policies(store, name).await?)
        } else {
            self.internal_user_policies(store, name).await?
        };
        // returned policy could be empty, we use set to de-duplicate.
        let Some((mut policies, updated_at)) = found else {
            return Ok((Vec::new(), Timestamp::default()));
        };

        for group in self.effective_user_groups(name) {
            if store.get_users_sys_type() == SRV_USERS_SYS_TYPE && self.group_disabled(&group) {
                return Ok((Vec::new(), Timestamp::default()));
            }
            let (policy, _) = self.cached_or_loaded_mapped_policy(store, &group, REG_USER, true).await?;
            for mapped in policy.to_slice() {
                policies.add_entry(&mapped);
            }
        }

        Ok((policies.to_slice(), updated_at))
    }

    // groupDisabled - a disabled group returns no policy, this ensures the request is denied.
    fn group_disabled(&self, group: &str) -> bool {
        self.iam_groups_map.get(group).is_some_and(|group_info| group_info.status == STATUS_DISABLED)
    }

    // groupPolicyDBGet - policyDBGet of a group.
    async fn group_policy_db_get(&self, store: &dyn IamMappingLoader, name: &str, policy_present: bool) -> Result<(Vec<String>, Timestamp)> {
        if store.get_users_sys_type() == SRV_USERS_SYS_TYPE && self.group_disabled_or_load(store, name).await? {
            return Ok((Vec::new(), Timestamp::default()));
        }

        let (mut policy, ok) = self.cached_mapped_policy(name, REG_USER, true);
        if ok {
            return Ok((policy.to_slice(), policy.updated_at.clone()));
        }
        if !policy_present {
            self.load_missing_mapped_policy(store, name, REG_USER, true).await?;
            (policy, _) = self.cached_mapped_policy(name, REG_USER, true);
            return Ok((policy.to_slice(), policy.updated_at.clone()));
        }
        Ok((Vec::new(), Timestamp::default()))
    }

    // groupDisabledOrLoad - whether the group is disabled; a group the cache does not hold is loaded from the store.
    async fn group_disabled_or_load(&self, store: &dyn IamMappingLoader, name: &str) -> Result<bool> {
        if let Some(group_info) = self.iam_groups_map.get(name) {
            return Ok(group_info.status == STATUS_DISABLED);
        }
        // Go loads straight into c.iamGroupsMap here, while only holding the read lock. The cache is
        // shared (immutable) under the read lock, so the group is loaded into a scratch map instead and
        // is not memoized; the next cache reload picks it up.
        let mut loaded: HashMap<String, GroupInfo> = HashMap::new();
        store.load_group(&Ctx::background(), name, &mut loaded).await?;
        let group_info = loaded.get(name).ok_or_else(|| anyhow::Error::new(IamError::NoSuchGroup))?;
        Ok(group_info.status == STATUS_DISABLED)
    }

    // ldapUserPolicies - the policies and the update time of an LDAP user. For LDAP policy mapping is part of STS
    // users, we only need to lookup those mappings.
    async fn ldap_user_policies(&self, store: &dyn IamMappingLoader, name: &str) -> Result<(set::StringSet, Timestamp)> {
        // Attempt to load parent user mapping for STS accounts
        let (mut mp, _) = self.cached_or_loaded_mapped_policy(store, name, STS_USER, false).await?;
        if !self.mapping_allowed(&get_mapped_policy_path(name, STS_USER, false), &mp) {
            mp = MappedPolicy::default();
        }
        Ok((set::create_string_set(mp.to_slice()), mp.updated_at.clone()))
    }

    // internalUserPolicies - the policies and the update time of an internal IDP user; `None` when the user is not
    // valid or one of its groups is disabled: the request is denied. When looking for a user's policies, we also
    // check if the user and the groups they are member of are enabled.
    async fn internal_user_policies(&self, store: &dyn IamMappingLoader, name: &str) -> Result<Option<(set::StringSet, Timestamp)>> {
        let user = self.iam_users_map.get(name).cloned();
        if user.as_ref().is_some_and(|user| !user.credentials.is_valid()) {
            return Ok(None);
        }
        let user = user.unwrap_or_default();

        let mp = self.internal_user_mapping(store, name).await?;
        let mut policies = set::create_string_set(mp.to_slice());

        for group in &user.credentials.groups {
            if self.group_disabled(group) {
                return Ok(None);
            }
            let (policy, _) = self.cached_or_loaded_mapped_policy(store, group, REG_USER, true).await?;
            for policy_name in policy.to_slice() {
                policies.add_entry(&policy_name);
            }
        }
        Ok(Some((policies, mp.updated_at.clone())))
    }

    // internalUserMapping - for internal IDP regular/service account user accounts, the policy
    // mapping is iamUserPolicyMap. For STS accounts, the parent user would be
    // passed here and we lookup the mapping in iamSTSPolicyMap.
    async fn internal_user_mapping(&self, store: &dyn IamMappingLoader, name: &str) -> Result<MappedPolicy> {
        let (mp, ok) = self.cached_or_loaded_mapped_policy(store, name, REG_USER, false).await?;
        if ok {
            return Ok(mp);
        }
        // Since user "name" could be a parent user of an STS account, we look up
        // mappings for those too.
        let (mp, _) = self.cached_or_loaded_mapped_policy(store, name, STS_USER, false).await?;
        Ok(mp)
    }

    // `extractJWTClaims` reads the site replication state of the process, so the caller hands it in.
    pub fn update_user_with_claims(&mut self, key: &str, user_identity: UserIdentity, extract_jwt_claims: &dyn Fn(&UserIdentity) -> Result<jwt::MapClaims>) -> Result<()> {
        let mut user_identity = user_identity;
        if user_identity.credentials.session_token != "" {
            let jwt_claims = extract_jwt_claims(&user_identity)?;
            user_identity.credentials.claims = jwt_claims.map().into_iter().collect();
        }
        if user_identity.credentials.is_temp() && !user_identity.credentials.is_service_account() {
            self.iam_sts_accounts_map.insert(key.to_string(), user_identity);
        } else {
            self.iam_users_map.insert(key.to_string(), user_identity);
        }
        self.updated_at = Timestamp::now();
        Ok(())
    }
}

/// Context value: the member grants a group record is merged with.
#[derive(Default, Clone)]
pub struct IamGroupGrants(pub HashMap<String, Timestamp>);

// memberGrantMode - how the members of a group record are granted: by an edit of the group, or by the replication of
// a record of `origin` (`grants` are the member grants of a versioned record).
struct MemberGrantMode {
    origin: Timestamp,
    replicated: bool,
    grants: Option<HashMap<String, Timestamp>>,
}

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
    fn merge_group_members(&self, gi: &mut GroupInfo, members: &[String], grant: &MemberGrantMode) -> Result<()> {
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
    fn replicated_grant_time(&self, gi: &GroupInfo, current: &set::StringSet, member: &str, grant: &MemberGrantMode) -> Result<Option<Timestamp>> {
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
    fn local_grant_time(&self, gi: &mut GroupInfo, current: &set::StringSet, member: &str) -> Option<Timestamp> {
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
    fn check_group_member_user(&self, member: &str) -> Result<()> {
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

/// Context value: records older than this boundary are revoked on apply.
#[derive(Clone)]
pub struct IamRecordBoundary(pub Timestamp);

/// Context value: the replication time of the IAM item being applied.
#[derive(Clone)]
pub struct IamReplicationAt(pub Timestamp);

pub fn iam_replication_time(ctx: &Ctx) -> (Timestamp, bool) {
    match ctx.value::<IamReplicationAt>().map(|replication_at| replication_at.0) {
        Some(at) => (at, true),
        None => (Timestamp::default(), false),
    }
}
