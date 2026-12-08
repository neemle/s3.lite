use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::{
    GroupInfo, get_group_info_path,
};
use s3lite_ports::cmd::iam_cache::{IamCache, IamMappingLoader};
use crate::ports::iam::MappedPolicyKey;
use s3lite_time::Timestamp;
use crate::s3_client::pkg::set;
use crate::admin_types;
use crate::domain::kernel::pathx;
use crate::iam_store::iam_store_sys::IAMStoreSys;
use crate::iam_store::iam_write_guard::IamWriteGuard;
use crate::iam_store::group_member_removal::GroupMemberRemoval;

impl IAMStoreSys {
    // RemoveUsersFromGroup - removes users from group, deleting it if it is empty.
    pub async fn remove_users_from_group(&self, ctx: &Ctx, group: &str, members: Vec<String>) -> Result<Timestamp> {
        if group.is_empty() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let mut cache = self.lock().await;

        let (_, replicated) = iam_replication_time(ctx);
        if !members.is_empty() {
            self.check_iam_revision(ctx, &mut cache, &get_group_info_path(group), false).await?;
        }

        Self::validate_group_removal(&cache, group, &members, replicated)?;

        if members.is_empty() {
            return self.delete_group(ctx, &mut cache, group, replicated).await;
        }

        self.remove_members_from_group(ctx, &mut cache, GroupMemberRemoval::new(group, &members, false)).await
    }

    // The members must be regular users, the group must exist (a replicated empty deletion may find it gone), and a
    // local deletion needs an empty group.
    pub(super) fn validate_group_removal(cache: &IamCache, group: &str, members: &[String], replicated: bool) -> Result<()> {
        // Validate that all members exist.
        for member in members {
            let Some(user) = cache.iam_users_map.get(member) else {
                return Err(anyhow::Error::new(IamError::NoSuchUser));
            };
            let credentials = &user.credentials;
            if credentials.is_temp() || credentials.is_service_account() {
                return Err(anyhow::Error::new(IamError::IAMActionNotAllowed));
            }
        }

        let group_info = cache.iam_groups_map.get(group);
        if group_info.is_none() && (!replicated || !members.is_empty()) {
            return Err(anyhow::Error::new(IamError::NoSuchGroup));
        }

        // Check if attempting to delete a non-empty group.
        let group_info = group_info.cloned().unwrap_or_default();
        if !replicated && members.is_empty() && !cache.effective_group_members(&group_info).is_empty() {
            return Err(anyhow::Error::new(IamError::GroupNotEmpty));
        }
        Ok(())
    }

    // Deletes the group record and its policy mapping (the members were removed before).
    pub(super) async fn delete_group(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, group: &str, replicated: bool) -> Result<Timestamp> {
        // Commit the group revision before attempting dependent cleanup. A
        // newer mapping cannot veto a deletion or conceal an older boundary.
        let mut revocation = IamGroupRevocation { require_empty: !replicated, ..Default::default() };
        let saved = self.save_iam_revision(ctx, cache, IamRevisionTarget { path: &get_group_info_path(group), opts: vec![] }, &mut revocation).await;
        let retained = matches!(&saved, Err(error) if s3lite_errkit::has(error, &IamRevisionError::RevocationRetained));
        if let Err(error) = saved
            && !retained {
                return Err(error);
            }
        let updated_at = revocation.group_info.revoked_before.clone();
        cache.remove_group_from_memberships_map(group);
        if retained {
            cache.iam_groups_map.insert(group.to_string(), revocation.group_info.clone());
            cache.update_group_memberships_map(group, Some(&revocation.group_info));
        } else {
            cache.iam_groups_map.remove(group);
        }
        cache.updated_at = Timestamp::now();
        let cleanup = self.delete_mapped_policy(&with_iam_replication_time(ctx, updated_at.clone()), cache, MappedPolicyKey { name: group, user_type: REG_USER, is_group: true }).await;
        if cache.iam_group_policy_map.get(group).is_some_and(|mapped_policy| !mapped_policy.updated_at.is_after(&updated_at)) {
            cache.iam_group_policy_map.remove(group);
        }
        if let Err(cleanup_error) = cleanup
            && !s3lite_errkit::has(&cleanup_error, &IamRevisionError::StaleUpdate) {
                return Err(IamCommittedCleanupError { err: cleanup_error, retained }.into());
            }
        Ok(updated_at)
    }

    // SetGroupStatus - updates group status
    pub async fn set_group_status(&self, ctx: &Ctx, group: &str, enabled: bool) -> Result<Timestamp> {
        if group.is_empty() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let mut cache = self.lock().await;

        let Some(existing) = cache.iam_groups_map.get(group) else {
            return Err(anyhow::Error::new(IamError::NoSuchGroup));
        };
        let mut group_info = existing.clone();

        group_info.status = if enabled { STATUS_ENABLED } else { STATUS_DISABLED }.to_string();
        group_info.updated_at = utc_now();
        self.save_group_info(&ctx.with_value(IamGroupMutation { status_only: true, ..Default::default() }), &mut cache, group, &mut group_info).await?;

        cache.iam_groups_map.insert(group.to_string(), group_info.clone());
        cache.updated_at = Timestamp::now();

        Ok(group_info.updated_at.clone())
    }

    // GetGroupDescription - builds up group description
    pub async fn get_group_description(&self, group: &str) -> Result<admin_types::GroupDesc> {
        let cache = self.rlock();

        let (policies, updated_at) = cache.policy_db_get(self, group, true, false).await?;

        let policy = policies.join(",");

        if self.get_users_sys_type() != SRV_USERS_SYS_TYPE.get() {
            return Ok(admin_types::GroupDesc {
                name: group.to_string(),
                policy,
                updated_at,
                ..Default::default()
            });
        }

        let group_info = match cache.iam_groups_map.get(group) {
            Some(group_info) => group_info.clone(),
            None => {
                // policyDBGet found the group in the store but could not memoize it into the (shared) cache.
                let mut loaded: HashMap<String, GroupInfo> = HashMap::new();
                self.load_group(&Ctx::background(), group, &mut loaded).await?;
                loaded.remove(group).expect("load_group returned Ok without the group it was asked for")
            }
        };

        Ok(admin_types::GroupDesc {
            name: group.to_string(),
            status: group_info.status.clone(),
            members: cache.effective_group_members(&group_info),
            policy,
            updated_at: group_info.updated_at.clone(),
        })
    }

    // updateGroups updates the group from the persistent store, and also related policy mapping if any.
    pub async fn update_groups(&self, ctx: &Ctx, cache: &mut IamCache) -> Result<Vec<String>> {
        let mut group_set = set::new_string_set();
        if let Some(iam_os) = self.iam_storage_api.as_any().downcast_ref::<IAMObjectStore>() {
            let listed_config_items = iam_os.list_all_iam_config_items(ctx).await?;
            if self.get_users_sys_type() == SRV_USERS_SYS_TYPE.get() {
                let groups_list = listed_config_items.get(GROUPS_LIST_KEY).cloned().unwrap_or_default();
                Self::reload_listed_groups(iam_os, ctx, cache, &groups_list, &mut group_set).await?;
            }

            let group_policy_mappings_list = listed_config_items.get(POLICY_DB_GROUPS_LIST_KEY).cloned().unwrap_or_default();
            Self::reload_listed_group_policy_mappings(iam_os, ctx, cache, &group_policy_mappings_list, &mut group_set).await?;

            return Ok(group_set.to_slice());
        }

        // For etcd just return from cache.
        for group in cache.iam_groups_map.keys() {
            group_set.add_entry(group);
        }

        for (group, _) in snapshot(&cache.iam_group_policy_map) {
            group_set.add_entry(&group);
        }

        Ok(group_set.to_slice())
    }

    // Reloads each listed group record; a group that vanished is dropped from the cache.
    pub(super) async fn reload_listed_groups(iam_os: &IAMObjectStore, ctx: &Ctx, cache: &mut IamCache, listed: &[String], group_set: &mut set::StringSet) -> Result<()> {
        for item in listed {
            let group = pathx::dir(item);
            match iam_os.load_group(ctx, &group, &mut cache.iam_groups_map).await {
                Ok(()) => group_set.add_entry(&group),
                Err(error) if s3lite_errkit::has(&error, &IamError::NoSuchGroup) => {
                    cache.iam_groups_map.remove(&group);
                }
                Err(error) => return Err(anyhow!("unable to load the group: {error}")),
            }
        }
        Ok(())
    }

    // Reloads each listed group policy mapping; a mapping that vanished is dropped from the cache.
    pub(super) async fn reload_listed_group_policy_mappings(iam_os: &IAMObjectStore, ctx: &Ctx, cache: &mut IamCache, listed: &[String], group_set: &mut set::StringSet) -> Result<()> {
        for item in listed {
            let group = item.strip_suffix(".json").unwrap_or(item);
            match iam_os.load_mapped_policy(ctx, MappedPolicyKey { name: group, user_type: REG_USER, is_group: true }, &cache.iam_group_policy_map).await {
                Ok(()) => group_set.add_entry(group),
                Err(error) if s3lite_errkit::has(&error, &IamError::NoSuchPolicy) => {
                    cache.iam_group_policy_map.remove(group);
                }
                Err(error) => return Err(anyhow!("unable to load the policy mapping for the group: {error}")),
            }
        }
        Ok(())
    }

    // ListGroups - lists groups. Since this is not going to be a frequent
    // operation, we fetch this info from storage, and refresh the cache as well.
    pub async fn list_groups(&self, ctx: &Ctx) -> Result<Vec<String>> {
        let mut cache = self.lock().await;

        self.update_groups(ctx, &mut cache).await
    }

    // listGroups - lists groups - fetch groups from cache
    pub async fn list_cached_groups(&self, _ctx: &Ctx) -> Result<Vec<String>> {
        let cache = self.rlock();

        let mut groups: Vec<String> = Vec::new();
        if self.get_users_sys_type() == SRV_USERS_SYS_TYPE.get() {
            groups.extend(cache.iam_groups_map.keys().cloned());
        }

        if self.get_users_sys_type() == LDAP_USERS_SYS_TYPE {
            groups.extend(snapshot(&cache.iam_group_policy_map).into_iter().map(|(group, _)| group));
        }
        Ok(groups)
    }
}
