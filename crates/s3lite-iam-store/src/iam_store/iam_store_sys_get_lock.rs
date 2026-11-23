use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::{
    MappedPolicy, UserIdentity, get_group_info_path, new_group_info,
};
use s3lite_ports::cmd::iam_cache::{IamCache, IamMappingLoader};
use s3lite_time::Timestamp;
use crate::s3_client::pkg::set;
use crate::iam_store::iam_format_policy_cache::{read_cache, write_cache};
use crate::iam_store::iam_store_sys::IAMStoreSys;
use crate::iam_store::iam_write_guard::IamWriteGuard;
use crate::iam_store::group_member_removal::GroupMemberRemoval;

impl IAMStoreSys {
    /// Go's `store.lock()`: `writeMu`, then the cache write lock; released when the guard drops. Waiting for another
    /// writer suspends the task (the holder keeps `writeMu` across its storage awaits); it never parks a worker.
    pub async fn lock(&self) -> IamWriteGuard<'_> {
        let write_mu = self.write_mu.lock().await;
        let lock: &parking_lot::RwLock<IamCache> = self.iam_storage_api.cache_lock();
        IamWriteGuard { cache: Some(write_cache(lock)), lock, _write_mu: write_mu }
    }

    /// The cache read lock (Go's `store.rlock()`; it does not take `writeMu`); released when the guard drops.
    pub fn rlock(&self) -> parking_lot::RwLockReadGuard<'_, IamCache> {
        read_cache(self.iam_storage_api.cache_lock())
    }

    // HasWatcher - returns if the storage system has a watcher.
    pub fn has_watcher(&self) -> bool {
        // TODO(port): Go interface assertion `.(iamStorageWatcher)`
        self.iam_storage_api.as_any().is::<IAMEtcdStore>()
    }

    // GetUser - fetches credential from memory.
    pub fn get_user(&self, user: &str) -> (UserIdentity, bool) {
        let cache = self.rlock();

        // Check the sts map when the regular map has no such user.
        let found = cache.iam_users_map.get(user).or_else(|| cache.iam_sts_accounts_map.get(user)).cloned();
        let Some(identity) = found else {
            return (UserIdentity::default(), false);
        };
        if !identity.credentials.parent_user.is_empty() {
            let revocation = cache.user_revocation(&identity.credentials.parent_user);
            let revoked = revocation.deleted || !iam_credential_survives_revocation(&identity.credentials, revocation.revoked_before.clone());
            if revoked || cache.parent_disabled(&identity.credentials) {
                return (UserIdentity::default(), false);
            }
        }
        (identity, true)
    }

    // GetMappedPolicy - fetches mapped policy from memory.
    pub fn get_mapped_policy(&self, name: &str, is_group: bool) -> (MappedPolicy, bool) {
        self.rlock().cached_mapped_policy(name, REG_USER, is_group)
    }

    // GroupNotificationHandler - updates in-memory cache on notification of
    // change (e.g. peer notification for object storage and etcd watch
    // notification).
    pub async fn group_notification_handler(&self, ctx: &Ctx, group: &str) -> Result<()> {
        let mut cache = self.lock().await;

        match self.load_group(ctx, group, &mut cache.iam_groups_map).await {
            Ok(()) => {}
            Err(error) if s3lite_errkit::has(&error, &IamError::NoSuchGroup) => {
                // group does not exist - so remove from memory.
                cache.remove_group_from_memberships_map(group);
                cache.iam_groups_map.remove(group);
                cache.iam_group_policy_map.remove(group);

                cache.updated_at = Timestamp::now();
                return Ok(());
            }
            Err(error) => return Err(error),
        }

        let group_info = cache.iam_groups_map.get(group).cloned().unwrap_or_default();

        // Updating the group memberships cache happens in two steps:
        //
        // 1. Remove the group from each user's list of memberships.
        // 2. Add the group to each member's list of memberships.
        //
        // This ensures that regardless of members being added or
        // removed, the cache stays current.
        cache.remove_group_from_memberships_map(group);
        cache.update_group_memberships_map(group, Some(&group_info));
        cache.updated_at = Timestamp::now();
        Ok(())
    }

    // PolicyDBGet - fetches policies associated with the given user or group, and
    // additional groups if provided.
    pub async fn policy_db_get(&self, name: &str, groups: &[String]) -> Result<Vec<String>> {
        if name.is_empty() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let cache = self.rlock();

        let get_policies = || async {
            // The read lock taken above is the one that covers this access (taking another one here, and never
            // releasing it, leaked a shared lock per call, which blocked every later writer).
            let (mut policies, _) = cache.policy_db_get(self, name, false, false).await?;

            let user_policy_present = !policies.is_empty();

            let group_policies = cache.policy_db_get_groups(self, user_policy_present, groups).await?;

            // the policies of the groups the user belongs to are in the user's own list already: every policy is named once
            for policy in group_policies {
                if !policies.contains(&policy) {
                    policies.push(policy);
                }
            }
            Ok::<Vec<String>, Error>(policies)
        };
        if let Some(singleflight) = &self.policy {
            let (result, _) = singleflight.work(name, || async { get_policies().await.map_err(s3lite_errkit::Shared::new) }).await;
            return result.map_err(|shared| shared.error());
        }
        get_policies().await
    }

    // AddUsersToGroup - adds users to group, creating the group if needed.
    pub async fn add_users_to_group(&self, ctx: &Ctx, group: &str, members: Vec<String>) -> Result<Timestamp> {
        if group.is_empty() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let mut cache = self.lock().await;

        self.check_iam_revision(ctx, &mut cache, &get_group_info_path(group), false).await?;

        // Set the group as enabled by default when it doesn't exist.
        let mut group_info = cache.iam_groups_map.get(group).cloned().unwrap_or_else(|| new_group_info(Vec::new()));
        let revision = self.revision_index().get(&get_group_info_path(group));
        if revision.revoked_before.is_after(&group_info.revoked_before) {
            group_info.revoked_before = revision.revoked_before.clone();
        }
        let (mut group_info, add_result) = cache.add_group_members(ctx, group_info, &members);
        add_result?;

        self.save_group_info(&ctx.with_value(IamGroupMutation { members: members.clone(), ..Default::default() }), &mut cache, group, &mut group_info).await?;

        cache.iam_groups_map.insert(group.to_string(), group_info.clone());

        cache.remove_group_from_memberships_map(group);
        cache.update_group_memberships_map(group, Some(&group_info));

        cache.updated_at = Timestamp::now();
        Ok(group_info.updated_at.clone())
    }
}

impl IAMStoreSys {
    // helper function - does not take any locks. Updates only cache if
    // updateCacheOnly is set.
    pub async fn remove_members_from_group(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, removal: GroupMemberRemoval<'_>) -> Result<Timestamp> {
        let GroupMemberRemoval { group, members, update_cache_only } = removal;
        let Some(existing) = cache.iam_groups_map.get(group) else {
            return Err(anyhow::Error::new(IamError::NoSuchGroup));
        };
        let mut group_info = existing.clone();

        let remaining = set::create_string_set(group_info.members.clone());
        let removed = set::create_string_set(members.to_vec());
        group_info.members = remaining.difference(removed).to_slice();

        group_info.updated_at = utc_now();
        if !update_cache_only {
            self.save_group_info(&ctx.with_value(IamGroupMutation { members: members.to_vec(), remove: true, ..Default::default() }), cache, group, &mut group_info).await?;
        }
        cache.iam_groups_map.insert(group.to_string(), group_info.clone());

        // update user-group membership map
        for member in members {
            let Some(memberships) = cache.iam_user_group_memberships.get(member) else {
                continue;
            };
            let mut memberships = memberships.clone();
            memberships.remove_entries(group);
            cache.iam_user_group_memberships.insert(member.clone(), memberships);
        }

        cache.updated_at = Timestamp::now();
        Ok(group_info.updated_at.clone())
    }
}
