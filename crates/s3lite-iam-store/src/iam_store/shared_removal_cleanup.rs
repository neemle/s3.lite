// What a deletion additionally rewrites on a store the original server reads too: that server knows no tombstones and no
// revocation boundaries, so what it must not find is removed from the records themselves.
use crate::iam_store::deletion_cleanup::DeletionCleanup;
use crate::iam_store::group_member_removal::GroupMemberRemoval;
use crate::removed_records::removals_are_real;
use crate::internal::auth;
use crate::{IAMStoreSys, IAMUserType, IamWriteGuard, SRV_USERS_SYS_TYPE, STS_USER, SVC_USER, with_iam_replication_time};
use s3lite_ports::cmd::iam_cache::iam_replication_time;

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

    // Takes the deleted user out of the records of its groups; a membership granted after the deletion stays.
    pub(super) async fn remove_from_group_records(&self, cache: &mut IamWriteGuard<'_>, cleanup: &mut DeletionCleanup<'_>) {
        if !self.removals_are_real() || self.get_users_sys_type() != SRV_USERS_SYS_TYPE {
            return;
        }
        let removed = [cleanup.access_key.to_string()];
        let member_of: Vec<_> = cache.iam_groups_map.iter()
            .filter(|(_, group)| group.members.contains(&removed[0]))
            .filter(|(_, group)| !group.member_grants.get(&removed[0]).is_some_and(|granted| granted.is_after(&cleanup.boundary)))
            .map(|(name, group)| (name.clone(), group.updated_at.clone()))
            .collect();
        for (name, updated_at) in member_of {
            let (at, _) = iam_replication_time(&cleanup.ctx);
            let ctx = if updated_at.is_after(&at) { with_iam_replication_time(&cleanup.ctx, updated_at) } else { cleanup.ctx.clone() };
            let outcome = self.remove_members_from_group(&ctx, cache, GroupMemberRemoval::new(&name, &removed, false)).await;
            cleanup.record(outcome.map(drop));
        }
    }
}
