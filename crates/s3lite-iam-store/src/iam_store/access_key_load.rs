use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::MappedPolicy;
use s3lite_ports::cmd::iam_cache::{IamCache, IamMappingLoader, new_iam_cache};
use crate::ports::iam::MappedPolicyKey;
use s3lite_time::Timestamp;
use crate::iam_store::without_absent::reject_unless_absent;
use crate::iam_store::iam_store_sys::IAMStoreSys;

/// The load of everything one access key needs (its identity, its parent, the policy mappings and policy documents)
/// into a fresh cache that is then merged into the live one.
pub(super) struct AccessKeyLoad<'a> {
    pub(super) store: &'a IAMStoreSys,
    pub(super) access_key: &'a str,
    pub(super) group_load: bool,
}

impl AccessKeyLoad<'_> {
    // Loads the user (service account first, then regular, then STS account) with its parent and the mapped policies
    // into `cache`. Gives the failure of the last lookup (an absence is still reported) and the access key of the STS
    // account found (empty when none), or the error that aborts the load.
    async fn load_identity(&self, ctx: &Ctx, cache: &mut IamCache) -> std::result::Result<(Option<Error>, String), Error> {
        let (mut error, mut found) = self.load_service_account(ctx, cache).await?;

        if !found {
            error = reject_unless_absent(self.store.load_user(ctx, self.access_key, REG_USER, &mut cache.iam_users_map).await.err())?;
            found = cache.iam_users_map.contains_key(self.access_key);
            if found {
                self.load_mapping(ctx, cache, self.access_key, REG_USER).await;
            }
        }

        // Check for STS account
        let mut sts_access_key = String::new();
        if !found {
            error = self.store.load_user(ctx, self.access_key, STS_USER, &mut cache.iam_sts_accounts_map).await.err();
            if let Some(sts_account) = cache.iam_sts_accounts_map.get(self.access_key).cloned() {
                sts_access_key = sts_account.credentials.access_key.clone();
                // Load mapped policy
                self.load_mapping(ctx, cache, &sts_account.credentials.parent_user, STS_USER).await;
            }
        }
        Ok((error, sts_access_key))
    }

    // Looks for a service account first; when there is one, its parent user and mapped policies are loaded too.
    // Gives the failure of the last lookup and whether the access key is a service account.
    async fn load_service_account(&self, ctx: &Ctx, cache: &mut IamCache) -> std::result::Result<(Option<Error>, bool), Error> {
        let error = reject_unless_absent(self.store.load_user(ctx, self.access_key, SVC_USER, &mut cache.iam_users_map).await.err())?;

        let Some(service_account) = cache.iam_users_map.get(self.access_key).cloned() else {
            return Ok((error, false));
        };
        // Load parent user and mapped policies.
        let parent_user = &service_account.credentials.parent_user;
        if self.store.get_users_sys_type() != SRV_USERS_SYS_TYPE {
            // In case of LDAP the parent user's policy mapping needs to be loaded into sts map
            self.load_mapping(ctx, cache, parent_user, STS_USER).await;
            return Ok((error, true));
        }
        let parent_error = self.store.load_user(ctx, parent_user, REG_USER, &mut cache.iam_users_map).await.err();
        self.load_mapping(ctx, cache, parent_user, REG_USER).await;
        Ok((parent_error, true))
    }

    // NOTE: we are not worried about loading errors from policies.
    async fn load_mapping(&self, ctx: &Ctx, cache: &IamCache, name: &str, user_type: IAMUserType) {
        let policy_map = if user_type == STS_USER { &cache.iam_sts_policy_map } else { &cache.iam_user_policy_map };
        let _ = self.store.load_mapped_policy_with_retry(ctx, MappedPolicyKey { name, user_type, is_group: false }, policy_map, 3).await;
    }

    // Load any associated policy definitions
    // NOTE: we are not worried about loading errors from policies.
    pub(super) async fn load_policy_docs(&self, ctx: &Ctx, cache: &mut IamCache, mapped_policy: &MappedPolicy) {
        for policy in mapped_policy.to_slice() {
            if !cache.iam_policy_docs_map.contains_key(&policy) {
                let _ = self.store.load_policy_doc_with_retry(ctx, &policy, &mut cache.iam_policy_docs_map, 3).await;
            }
        }
    }

    // The fresh cache of the access key, with the failure of the identity lookups (None for the cache when the load
    // has to abort).
    async fn populate(&self, ctx: &Ctx) -> (Option<IamCache>, Option<Error>) {
        let mut new_cache = new_iam_cache();
        new_cache.revisions = Some(self.store.revision_index());

        let (error, sts_access_key) = match self.load_identity(ctx, &mut new_cache).await {
            Ok(loaded) => loaded,
            Err(error) => return (None, Some(error)),
        };

        let user_policies = new_cache.iam_user_policy_map.get(self.access_key).map_or_default(|entry| entry.value().clone());
        self.load_policy_docs(ctx, &mut new_cache, &user_policies).await;

        let sts_policies = new_cache.iam_sts_policy_map.get(&sts_access_key).map_or_default(|entry| entry.value().clone());
        self.load_policy_docs(ctx, &mut new_cache, &sts_policies).await;

        if self.group_load {
            // NOTE: we are not worried about loading errors from groups.
            let _ = self.store.update_groups(ctx, &mut new_cache).await;
            new_cache.build_user_group_memberships();
        }

        (Some(new_cache), error)
    }

    pub(super) async fn load(&self, ctx: &Ctx) -> Result<()> {
        let loaded_at = Timestamp::now();
        let (new_cache, error) = self.populate(ctx).await;
        if let Some(error) = error {
            return Err(error);
        }
        let mut new_cache = new_cache.unwrap();

        let mut cache = self.store.lock().await;

        if cache.updated_at.is_after(&loaded_at) {
            let mut repopulated: Option<IamCache> = None;
            let repopulated_slot = &mut repopulated;
            self.store.with_iam_storage(ctx, &mut cache, |ctx| async move {
                let (fresh_cache, error) = self.populate(&ctx).await;
                *repopulated_slot = fresh_cache;
                error.map_or(Ok(()), Err)
            }).await?;
            if let Some(fresh_cache) = repopulated {
                new_cache = fresh_cache;
            }
        }

        Self::merge_into(&mut cache, &new_cache);
        Ok(())
    }

    // We need to merge the new cache with the existing cache because the
    // periodic IAM reload is partial. The periodic load here is to account.
    fn merge_into(cache: &mut IamCache, new_cache: &IamCache) {
        for (group, mapped_policy) in snapshot(&new_cache.iam_group_policy_map) {
            cache.iam_group_policy_map.insert(group, mapped_policy);
        }

        cache.iam_groups_map.extend(new_cache.iam_groups_map.clone());

        cache.iam_policy_docs_map.extend(new_cache.iam_policy_docs_map.clone());

        cache.iam_user_group_memberships.extend(new_cache.iam_user_group_memberships.clone());

        for (user, mapped_policy) in snapshot(&new_cache.iam_user_policy_map) {
            cache.iam_user_policy_map.insert(user, mapped_policy);
        }

        cache.iam_users_map.extend(new_cache.iam_users_map.clone());

        cache.iam_sts_accounts_map.extend(new_cache.iam_sts_accounts_map.clone());

        for (name, mapped_policy) in snapshot(&new_cache.iam_sts_policy_map) {
            cache.iam_sts_policy_map.insert(name, mapped_policy);
        }

        cache.updated_at = Timestamp::now();
    }
}
