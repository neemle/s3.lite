use s3lite_time::Timestamp;
use s3lite_types::domain::types::typed_errors::IamError;
use s3lite_types::reloc::iam::{
    GroupInfo, IAMUserType, LDAP_USERS_SYS_TYPE, MappedPolicy, REG_USER, SRV_USERS_SYS_TYPE, STATUS_DISABLED, STS_USER,
    UserIdentity, get_mapped_policy_path,
};
use crate::prelude::Result;
use std::collections::HashMap;
use crate::s3_client::pkg::set;
use s3lite_ctx::Ctx;
use s3lite_auth::jwt;
use crate::ports::iam::MappedPolicyKey;
use crate::cmd::iam_cache::IamCache;
use crate::cmd::iam_cache::iam_cache_new::join_group_policies;
use crate::cmd::iam_cache::IamMappingLoader;

impl IamCache {
pub async fn policy_db_get_groups(&self, store: &dyn IamMappingLoader, user_policy_present: bool, groups: &[String]) -> Result<Vec<String>> {
        let internal_idp = store.get_users_sys_type() == SRV_USERS_SYS_TYPE.get();
        let policies = self.cached_group_policies(internal_idp, groups);
        if !policies.is_empty() {
            return Ok(policies);
        }

        if user_policy_present {
            // if user mapping present and no group policies found
            // rely on user policy for access, instead of fallback.
            return Ok(Vec::new());
        }

        // Load missing mappings only for groups that can grant a policy.
        // load like 10 groups at a time.
        use futures::StreamExt;
        let this = self;
        let eligible_groups: Vec<usize> = groups.iter().enumerate().filter_map(|(index, group)| {
            self.group_can_grant_policy(internal_idp, group).then_some(index)
        }).collect();
        let results: Vec<Result<Vec<String>>> = futures::stream::iter(eligible_groups)
            .map(move |index| async move { this.loaded_group_policy(store, &groups[index]).await })
            .buffered(10)
            .collect()
            .await;
        join_group_policies(policies, results)
    }

// cachedGroupPolicies - the policies of the groups the cache holds a mapping of. In the internal IDP mode a
    // group the cache does not know, or a disabled group, contributes no policy - this ensures the request is denied.
    fn cached_group_policies(&self, internal_idp: bool, groups: &[String]) -> Vec<String> {
        let mut policies: Vec<String> = Vec::new();
        for group in groups {
            if !self.group_can_grant_policy(internal_idp, group) {
                continue;
            }

            let (policy, ok) = self.cached_mapped_policy(group, REG_USER, true);
            if ok {
                policies.extend(policy.to_slice());
            }
        }
        policies
    }

    fn group_can_grant_policy(&self, internal_idp: bool, group: &str) -> bool {
        !internal_idp || self.iam_groups_map.get(group).is_some_and(|group_info| group_info.status != STATUS_DISABLED)
    }

// loadedGroupPolicy - loads the mapping of a group from the store and returns the policies of it; a group
    // without a mapping has no policies.
    pub(super) async fn loaded_group_policy(&self, store: &dyn IamMappingLoader, group: &str) -> Result<Vec<String>> {
        match store.load_mapped_policy(&Ctx::background(), MappedPolicyKey { name: group, user_type: REG_USER, is_group: true }, &self.iam_group_policy_map).await {
            Err(error) if s3lite_errkit::has(&error, &IamError::NoSuchPolicy) => Ok(Vec::new()),
            Err(error) => Err(error),
            Ok(()) => Ok(self.cached_mapped_policy(group, REG_USER, true).0.to_slice()),
        }
    }

// loadMissingMappedPolicy - loads the mapping of `name` from the store into the cache map of its kind;
    // a name without a mapping is not an error.
    pub(super) async fn load_missing_mapped_policy(&self, store: &dyn IamMappingLoader, name: &str, user_type: IAMUserType, is_group: bool) -> Result<()> {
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
    pub(super) async fn cached_or_loaded_mapped_policy(&self, store: &dyn IamMappingLoader, name: &str, user_type: IAMUserType, is_group: bool) -> Result<(MappedPolicy, bool)> {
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
            if store.get_users_sys_type() == SRV_USERS_SYS_TYPE.get() && self.group_disabled(&group) {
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
    pub(super) fn group_disabled(&self, group: &str) -> bool {
        self.iam_groups_map.get(group).is_some_and(|group_info| group_info.status == STATUS_DISABLED)
    }

// groupPolicyDBGet - policyDBGet of a group.
    pub(super) async fn group_policy_db_get(&self, store: &dyn IamMappingLoader, name: &str, policy_present: bool) -> Result<(Vec<String>, Timestamp)> {
        if store.get_users_sys_type() == SRV_USERS_SYS_TYPE.get() && self.group_disabled_or_load(store, name).await? {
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
    pub(super) async fn group_disabled_or_load(&self, store: &dyn IamMappingLoader, name: &str) -> Result<bool> {
        if let Some(group_info) = self.iam_groups_map.get(name) {
            return Ok(group_info.status == STATUS_DISABLED);
        }
        // The reference loads straight into c.iamGroupsMap here, while only holding the read lock. The
        // cache is shared (immutable) under the read lock, so the group is loaded into a scratch map
        // instead and is not memoized; the next cache reload picks it up.
        let mut loaded: HashMap<String, GroupInfo> = HashMap::new();
        store.load_group(&Ctx::background(), name, &mut loaded).await?;
        let group_info = loaded.get(name).ok_or_else(|| anyhow::Error::new(IamError::NoSuchGroup))?;
        Ok(group_info.status == STATUS_DISABLED)
    }

// ldapUserPolicies - the policies and the update time of an LDAP user. For LDAP policy mapping is part of STS
    // users, we only need to lookup those mappings.
    pub(super) async fn ldap_user_policies(&self, store: &dyn IamMappingLoader, name: &str) -> Result<(set::StringSet, Timestamp)> {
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
    pub(super) async fn internal_user_policies(&self, store: &dyn IamMappingLoader, name: &str) -> Result<Option<(set::StringSet, Timestamp)>> {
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
    pub(super) async fn internal_user_mapping(&self, store: &dyn IamMappingLoader, name: &str) -> Result<MappedPolicy> {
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
