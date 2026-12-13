// What a deletion additionally rewrites on a store the original server reads too: that server knows no tombstones and no
// revocation boundaries, so what it must not find is removed from the records themselves.
use crate::iam_store::deletion_cleanup::DeletionCleanup;
use crate::iam_store::group_member_removal::GroupMemberRemoval;
use crate::iam_group_revision::IamGroupMustExist;
use crate::removed_records::removals_are_real;
use crate::internal::auth;
use crate::{
    IAM_CONFIG_GROUPS_PREFIX, IAMStoreSys, IAMUserType, IamCommittedCleanupError, IamError, IamRevisionError, IamWriteGuard, REG_USER, SRV_USERS_SYS_TYPE,
    STS_USER, SVC_USER, get_mapped_policy_path, iam_log_if, load_iam_revision, with_iam_replication_time,
};
use anyhow::{Error, Result, anyhow};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::iam_cache::{IamMappingLoader, iam_replication_time};
use s3lite_time::Timestamp;

// What failed after the removal was committed. After a clean-up that was done first, the second pass only sweeps up what
// another node added meanwhile: the user is gone and its removal cannot be asked for again, so that is logged.
pub(super) fn report_committed_cleanup(ctx: &Ctx, failures: Vec<Option<Error>>, retained: bool, cleaned_first: bool) -> Result<()> {
    let Some(error) = s3lite_errkit::ErrorSet::join(failures) else {
        return Ok(());
    };
    let failure = Error::from(IamCommittedCleanupError { err: error, retained });
    if !cleaned_first {
        return Err(failure);
    }
    iam_log_if(ctx, Some(&failure), &[]);
    Ok(())
}

impl IAMStoreSys {
    pub(super) fn removals_are_real(&self) -> bool {
        removals_are_real(&self.auth.host.node.sys_dirs())
    }

    // A local removal of a user on a shared store cleans up first, as the original server does: what fails leaves the
    // user, and the removal can be asked for again (once the user is gone it cannot). True when that was done. A
    // replicated removal records the revocation first, and its peer retries it.
    pub(super) async fn clean_up_before_removal(
        &self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, access_key: &str, user_type: IAMUserType,
    ) -> Result<bool> {
        if !self.removals_are_real() || user_type != REG_USER || iam_replication_time(ctx).1 {
            return Ok(false);
        }
        // The mapping is rewritten last: one that cannot be read stops the removal before it has changed anything.
        let mapping = get_mapped_policy_path(access_key, user_type, false);
        load_iam_revision(ctx, self.iam_storage_api.as_ref(), &mapping).await?;
        let mut cleanup = DeletionCleanup::new(ctx, access_key, Timestamp::now());
        self.clean_up_after_user_deletion(cache, user_type, &mut cleanup).await;
        s3lite_errkit::ErrorSet::join(cleanup.failures).map_or(Ok(true), Err)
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
        if !self.removals_are_real() || self.get_users_sys_type() != SRV_USERS_SYS_TYPE || cleanup.stays {
            return;
        }
        for name in self.names_to_clean(IAM_CONFIG_GROUPS_PREFIX, cleanup).await {
            let removed = self.remove_from_stored_group(cache, &name, cleanup).await;
            cleanup.record(removed);
        }
    }

    // Reads the group as it is stored into the cache; false when there is no such group.
    async fn refresh_group(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, name: &str) -> Result<bool> {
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

    async fn remove_from_stored_group(&self, cache: &mut IamWriteGuard<'_>, name: &str, cleanup: &DeletionCleanup<'_>) -> Result<()> {
        if !self.refresh_group(&cleanup.ctx, cache, name).await? {
            return Ok(());
        }
        if !holds_membership_to_remove(cache, name, cleanup) {
            return Ok(());
        }
        let removed = [cleanup.access_key.to_string()];
        let group = cache.iam_groups_map.get(name).cloned().unwrap_or_default();
        let (at, _) = iam_replication_time(&cleanup.ctx);
        let ctx = if group.updated_at.is_after(&at) { with_iam_replication_time(&cleanup.ctx, group.updated_at) } else { cleanup.ctx.clone() };
        let ctx = ctx.with_value(IamGroupMustExist);
        match self.remove_members_from_group(&ctx, cache, GroupMemberRemoval::new(name, &removed, false)).await {
            // a change between the read and the write is no newer word about this membership: the removal is not done
            Err(error) if s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate) => {
                self.group_changed_meanwhile(cache, name, cleanup).await
            }
            outcome => outcome.map(drop),
        }
    }

    // A group that is gone by now, or that another node took the user out of, needs nothing; one that changed and still
    // has the user does.
    async fn group_changed_meanwhile(&self, cache: &mut IamWriteGuard<'_>, name: &str, cleanup: &DeletionCleanup<'_>) -> Result<()> {
        let changed = anyhow!("group {name} changed while the deleted user was taken out of it, repeat the deletion");
        let reread = self.refresh_group(&cleanup.ctx, cache, name).await;
        reread.and_then(|_| if holds_membership_to_remove(cache, name, cleanup) { Err(changed) } else { Ok(()) })
    }
}

// Whether the cached group has a membership of the deleted user that was not granted after the deletion.
fn holds_membership_to_remove(cache: &IamWriteGuard<'_>, name: &str, cleanup: &DeletionCleanup<'_>) -> bool {
    let user = cleanup.access_key;
    cache.iam_groups_map.get(name).is_some_and(|group| {
        let granted_since = group.member_grants.get(user).is_some_and(|granted| granted.is_after(&cleanup.boundary));
        group.members.iter().any(|member| member == user) && !granted_since
    })
}
