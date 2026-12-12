// What a deletion additionally rewrites on a store the original server reads too: that server knows no tombstones and no
// revocation boundaries, so what it must not find is removed from the records themselves.
use crate::iam_store::deletion_cleanup::DeletionCleanup;
use crate::iam_store::group_member_removal::GroupMemberRemoval;
use crate::iam_group_revision::IamGroupMustExist;
use crate::removed_records::removals_are_real;
use crate::internal::auth;
use crate::{
    IAM_CONFIG_GROUPS_PREFIX, IAMStoreSys, IAMUserType, IamError, IamRevisionError, IamWriteGuard, SRV_USERS_SYS_TYPE, STS_USER,
    SVC_USER, with_iam_replication_time,
};
use anyhow::{Result, anyhow};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::iam_cache::{IamMappingLoader, iam_replication_time};

impl IAMStoreSys {
    pub(super) fn removals_are_real(&self) -> bool {
        removals_are_real(&self.auth.host.node.sys_dirs())
    }

    // The key space of a derived credential whose record is deleted with its parent; none where the revocation boundary
    // of the parent suffices: it does for STS tokens (no permanent tombstone per short-lived random access key), except
    // on a shared store, as the original server knows no boundary.
    pub(super) fn derived_record_type(&self, credentials: &auth::Credentials) -> Option<IAMUserType> {
        if credentials.is_temp() {
            return self.removals_are_real().then_some(STS_USER);
        }
        credentials.is_service_account().then_some(SVC_USER)
    }

    // Takes the deleted user out of the records of its groups; a membership granted after the deletion stays. The groups
    // are those stored now: this node may not have cached one, or have cached it before another node changed or removed it.
    // A user that stays, because this deletion is older than its record, keeps its groups: the original server records no
    // time of a grant, so an old membership cannot be told from one that was given again.
    pub(super) async fn remove_from_group_records(&self, cache: &mut IamWriteGuard<'_>, cleanup: &mut DeletionCleanup<'_>) {
        let stays = cache.iam_users_map.contains_key(cleanup.access_key);
        if !self.removals_are_real() || self.get_users_sys_type() != SRV_USERS_SYS_TYPE || stays {
            return;
        }
        for name in self.names_to_clean(IAM_CONFIG_GROUPS_PREFIX, cleanup).await {
            let removed = self.remove_from_stored_group(cache, &name, cleanup).await;
            cleanup.record(removed);
        }
    }

    // Reads the group as it is stored into the cache; false when there is no such group.
    pub(super) async fn refresh_group(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, name: &str) -> Result<bool> {
        match self.load_group(ctx, name, &mut cache.iam_groups_map).await {
            Ok(()) => {
                let group = cache.iam_groups_map.get(name).cloned();
                cache.remove_group_from_memberships_map(name);
                cache.update_group_memberships_map(name, group.as_ref());
                Ok(true)
            }
            Err(error) if s3lite_errkit::has(&error, &IamError::NoSuchGroup) => {
                cache.remove_group_from_memberships_map(name);
                cache.iam_groups_map.remove(name);
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    pub(super) async fn remove_from_stored_group(&self, cache: &mut IamWriteGuard<'_>, name: &str, cleanup: &DeletionCleanup<'_>) -> Result<()> {
        if !self.refresh_group(&cleanup.ctx, cache, name).await? {
            return Ok(());
        }
        let removed = [cleanup.access_key.to_string()];
        let group = cache.iam_groups_map.get(name).cloned().unwrap_or_default();
        let granted_since = group.member_grants.get(&removed[0]).is_some_and(|granted| granted.is_after(&cleanup.boundary));
        if !group.members.contains(&removed[0]) || granted_since {
            return Ok(());
        }
        let (at, _) = iam_replication_time(&cleanup.ctx);
        let ctx = if group.updated_at.is_after(&at) { with_iam_replication_time(&cleanup.ctx, group.updated_at) } else { cleanup.ctx.clone() };
        let ctx = ctx.with_value(IamGroupMustExist);
        match self.remove_members_from_group(&ctx, cache, GroupMemberRemoval::new(name, &removed, false)).await {
            // a change between the read and the write is no newer word about this membership: the removal is not done
            Err(error) if s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate) => {
                self.group_changed_meanwhile(&cleanup.ctx, cache, name).await
            }
            outcome => outcome.map(drop),
        }
    }

    // A group that is gone by now needs nothing; one that changed still has the user.
    async fn group_changed_meanwhile(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, name: &str) -> Result<()> {
        let changed = anyhow!("group {name} changed while the deleted user was taken out of it, repeat the deletion");
        self.refresh_group(ctx, cache, name).await.and_then(|present| if present { Err(changed) } else { Ok(()) })
    }
}
