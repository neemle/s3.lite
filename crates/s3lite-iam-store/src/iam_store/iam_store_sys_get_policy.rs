use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::{
    PolicyDoc, UserIdentity, new_mapped_policy,
};
use s3lite_ports::cmd::iam_cache::{IamCache, IamMappingLoader};
use crate::pkg::policy;
use crate::ports::iam::MappedPolicyKey;
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::iam_store::iam_format_policy_cache::{account_status, filter_policies};
use crate::iam_store::iam_store_sys::IAMStoreSys;
use crate::iam_store::iam_write_guard::IamWriteGuard;

impl IAMStoreSys {
    // MergePolicies loads and combines the named policies. Only confirmed absent
    // policies may be omitted: a failed read could hide an explicit Deny.
    pub async fn merge_all_policies(&self, policy_name: &str) -> Result<(String, policy::Policy)> {
        let names: Vec<String> = new_mapped_policy(policy_name).to_slice().into_iter().filter(|name| !name.is_empty()).collect();
        {
            let cache = self.rlock();
            if names.iter().all(|name| cache.iam_policy_docs_map.contains_key(name)) {
                return Ok(filter_policies(&cache, policy_name, ""));
            }
        }

        // Re-read every document under the writer lock so a concurrent edit or
        // deletion cannot be overwritten by a stale lazy load. Publish the loaded
        // documents only when the whole selection succeeds.
        let mut cache = self.lock().await;
        let mut policies: Vec<String> = Vec::new();
        let mut to_merge: Vec<policy::Policy> = Vec::new();
        let mut loaded: HashMap<String, PolicyDoc> = HashMap::new();
        for name in &names {
            let Some(policy_doc) = self.policy_doc_for_merge(&mut cache, name, &mut loaded).await? else {
                continue;
            };
            policies.push(name.clone());
            to_merge.push(policy_doc.policy);
        }
        if !loaded.is_empty() {
            cache.iam_policy_docs_map.extend(loaded);
            cache.updated_at = Timestamp::now();
        }
        Ok((policies.join(","), policy::merge_all_policies(to_merge)))
    }

    // The cached document of a policy, else the one loaded from storage into `loaded`; None for a confirmed absent policy.
    pub(super) async fn policy_doc_for_merge(&self, cache: &mut IamWriteGuard<'_>, name: &str, loaded: &mut HashMap<String, PolicyDoc>) -> Result<Option<PolicyDoc>> {
        if let Some(found) = cache.iam_policy_docs_map.get(name) {
            return Ok(Some(found.clone()));
        }
        let ctx = Ctx::background().with_timeout(5 * std::time::Duration::from_secs(1));
        // Retain writeMu to serialize cache revisions, but let cached
        // authorization readers proceed while storage is unavailable.
        cache.unlock_cache();
        let load_result: Result<()> = self.load_policy_doc(&ctx, name, loaded).await;
        cache.relock_cache();
        ctx.cancel();
        match load_result {
            Ok(()) => {}
            Err(error) if s3lite_errkit::has(&error, &IamError::NoSuchPolicy) => return Ok(None),
            Err(error) => return Err(anyhow!("load IAM policy {name:?}: {error}")),
        }
        Ok(loaded.get(name).cloned())
    }

    // GetBucketUsers - returns users (not STS or service accounts) that have access
    // to the bucket. User is included even if a group policy that grants access to
    // the bucket is disabled.
    pub fn get_bucket_users(&self, bucket: &str) -> Result<HashMap<String, admin_types::UserInfo>> {
        if bucket.is_empty() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let cache = self.rlock();

        let mut result: HashMap<String, admin_types::UserInfo> = HashMap::new();
        for (user, identity) in &cache.iam_users_map {
            let credentials = &identity.credentials;
            if credentials.is_temp() || credentials.is_service_account() {
                continue;
            }
            let matched_policies = Self::bucket_policies_of_user(&cache, user, bucket);
            if !matched_policies.is_empty() {
                result.insert(user.clone(), admin_types::UserInfo {
                    policy_name: matched_policies,
                    status: account_status(credentials),
                    member_of: cache.effective_user_groups(user),
                    ..Default::default()
                });
            }
        }

        Ok(result)
    }

    // The comma separated names of the policies of the user (and of its groups) that match the bucket.
    pub(super) fn bucket_policies_of_user(cache: &IamCache, user: &str, bucket: &str) -> String {
        let mut policies: Vec<String> = Vec::new();
        let (user_policy, found) = cache.cached_mapped_policy(user, REG_USER, false);
        if found {
            policies.push(user_policy.policies);
            // As in the original server, the policies of groups count only for a user with a policy of its own.
            policies.extend(cache.effective_user_groups(user).into_iter().filter_map(|group| {
                let (group_policy, group_found) = cache.cached_mapped_policy(&group, REG_USER, true);
                group_found.then_some(group_policy.policies)
            }));
        }
        filter_policies(cache, &policies.join(","), bucket).0
    }

    // GetUsers - returns all users (not STS or service accounts).
    pub fn get_users(&self) -> HashMap<String, admin_types::UserInfo> {
        let cache = self.rlock();

        let mut result: HashMap<String, admin_types::UserInfo> = HashMap::new();
        for (user, identity) in &cache.iam_users_map {
            let credentials = &identity.credentials;

            if credentials.is_temp() || credentials.is_service_account() {
                continue;
            }
            let (mapped_policy, _) = cache.cached_mapped_policy(user, REG_USER, false);
            result.insert(user.clone(), admin_types::UserInfo {
                policy_name: mapped_policy.policies.clone(),
                status: account_status(credentials),
                member_of: cache.effective_user_groups(user),
                updated_at: mapped_policy.updated_at.clone(),
                ..Default::default()
            });
        }

        result
    }

    // GetUserInfo - get info on a user.
    pub async fn get_user_info(&self, name: &str) -> Result<admin_types::UserInfo> {
        if name.is_empty() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let cache = self.rlock();

        if self.get_users_sys_type() != SRV_USERS_SYS_TYPE {
            return self.external_user_info(&cache, name).await;
        }

        let Some(identity) = cache.iam_users_map.get(name) else {
            return Err(anyhow::Error::new(IamError::NoSuchUser));
        };
        let credentials = &identity.credentials;
        if credentials.is_temp() || credentials.is_service_account() {
            return Err(anyhow::Error::new(IamError::IAMActionNotAllowed));
        }
        let (mapped_policy, _) = cache.cached_mapped_policy(name, REG_USER, false);
        Ok(admin_types::UserInfo {
            policy_name: mapped_policy.policies,
            status: account_status(credentials),
            member_of: cache.effective_user_groups(name),
            updated_at: identity.updated_at.clone(),
            ..Default::default()
        })
    }

    // The user info of a user that lives in an external directory: it is known by its policy mapping or its groups.
    pub(super) async fn external_user_info(&self, cache: &IamCache, name: &str) -> Result<admin_types::UserInfo> {
        // If the user has a mapped policy or is a member of a group, we
        // return that info. Otherwise we return error.
        let child_of = |identities: &HashMap<String, UserIdentity>| identities.values().find(|identity| identity.credentials.parent_user == name).map(|identity| identity.credentials.groups.clone());
        let groups = child_of(&cache.iam_sts_accounts_map).or_else(|| child_of(&cache.iam_users_map)).unwrap_or_default();
        let (mut mapped_policy, mut found) = cache.cached_mapped_policy(name, REG_USER, false);
        if !found {
            (mapped_policy, found) = cache.cached_mapped_policy(name, STS_USER, false);
        }
        if !found {
            // Attempt to load parent user mapping for STS accounts
            let _ = self.load_mapped_policy(&Ctx::background(), MappedPolicyKey { name, user_type: STS_USER, is_group: false }, &cache.iam_sts_policy_map).await;
            (mapped_policy, found) = cache.cached_mapped_policy(name, STS_USER, false);
            if !found {
                return Err(anyhow::Error::new(IamError::NoSuchUser));
            }
        }

        Ok(admin_types::UserInfo {
            policy_name: mapped_policy.policies.clone(),
            member_of: groups,
            updated_at: mapped_policy.updated_at.clone(),
            ..Default::default()
        })
    }

    // PolicyMappingNotificationHandler - handles updating a policy mapping from storage.
    pub async fn policy_mapping_notification_handler(&self, ctx: &Ctx, user_or_group: &str, is_group: bool, user_type: IAMUserType) -> Result<()> {
        if user_or_group.is_empty() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let mut cache = self.lock().await;

        let policy_map: Arc<MappedPolicyMap> = if is_group {
            cache.iam_group_policy_map.clone()
        } else if user_type == STS_USER {
            cache.iam_sts_policy_map.clone()
        } else {
            cache.iam_user_policy_map.clone()
        };
        match self.load_mapped_policy(ctx, MappedPolicyKey { name: user_or_group, user_type, is_group }, &policy_map).await {
            Err(error) if s3lite_errkit::has(&error, &IamError::NoSuchPolicy) => {
                // This means that the policy mapping was deleted, so we update
                // the cache.
                policy_map.remove(user_or_group);
                cache.updated_at = Timestamp::now();
                Ok(())
            }
            other => other,
        }
    }

    // UserDeletionNotificationHandler refreshes all cached state affected by a
    // parent deletion. Reloading only a recreated parent would retain the older
    // children, policy, and group memberships in this node's cache.
    pub async fn user_deletion_notification_handler(&self, ctx: &Ctx, access_key: &str) -> Result<()> {
        if access_key.is_empty() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }
        let (groups, children) = {
            let cache = self.rlock();
            let groups = cache.iam_user_group_memberships.get(access_key).cloned().unwrap_or_default().to_slice();
            let children: Vec<String> = cache.iam_users_map.iter()
                .filter(|(_, identity)| identity.credentials.parent_user == access_key && identity.credentials.is_service_account())
                .map(|(key, _)| key.clone())
                .collect();
            (groups, children)
        };

        self.user_notification_handler(ctx, access_key, REG_USER).await?;
        self.policy_mapping_notification_handler(ctx, access_key, false, REG_USER).await?;
        // Temporary credentials are loaded on demand. Invalidate their cached
        // copies; a later request must revalidate them against persisted state.
        {
            let mut cache = self.lock().await;
            cache.iam_sts_accounts_map.retain(|_, identity| identity.credentials.parent_user != access_key);
            cache.updated_at = Timestamp::now();
        }
        for child in &children {
            self.user_notification_handler(ctx, child, SVC_USER).await?;
        }
        for group in &groups {
            self.group_notification_handler(ctx, group).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "bucket_group_access_tests.rs"]
mod tests;
