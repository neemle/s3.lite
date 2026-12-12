// A removal on a shared store is several steps: it is recorded, the record is deleted, then what derived from it. A stop
// or a failed step leaves records that the original server still reads, so every load finishes, from what is stored, what
// the kept removals say.
use crate::iam_etcd_store::IAMEtcdStore;
use crate::iam_store::deletion_cleanup::DeletionCleanup;
use crate::removed_records::KeptRemoval;
use crate::{
    IAM_CONFIG_GROUPS_PREFIX, IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX, IAM_CONFIG_STS_PREFIX, IAM_CONFIG_USERS_PREFIX,
    IAM_IDENTITY_FILE, IAMObjectStore, IAMStoreSys, IamWriteGuard, SRV_USERS_SYS_TYPE, STS_USER, SVC_USER, StoredIdentityKey,
    finish_iam_removal, iam_credential_survives_revocation, iam_log_if, load_iam_revision,
};
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;

// A user whose removal is kept: since when, and whether it is still removed (not created again).
struct RemovedUser {
    since: Timestamp,
    still_removed: bool,
}

// A failure is logged and the rest goes on: the next load tries again.
fn reported<T>(ctx: &Ctx, outcome: Result<T>) -> Option<T> {
    outcome.map_err(|error| iam_log_if(ctx, Some(&error), &[])).ok()
}

impl IAMStoreSys {
    pub(super) async fn finish_kept_removals(&self, ctx: &Ctx) {
        if !self.removals_are_real() {
            return;
        }
        let users = self.finish_left_records(ctx).await;
        if users.is_empty() {
            return;
        }
        let mut cache = self.lock().await;
        self.remove_old_children(ctx, &mut cache, &users).await;
        self.remove_old_memberships(ctx, &mut cache, &users).await;
    }

    // Deletes the records that their kept removals still find, and names the users those removals are about.
    async fn finish_left_records(&self, ctx: &Ctx) -> HashMap<String, RemovedUser> {
        let mut users = HashMap::new();
        for removal in reported(ctx, self.kept_removals(ctx).await).unwrap_or_default() {
            let Some(removal) = reported(ctx, removal) else { continue };
            users.extend(self.finish_left_record(ctx, &removal).await);
        }
        users
    }

    async fn finish_left_record(&self, ctx: &Ctx, removal: &KeptRemoval) -> Option<(String, RemovedUser)> {
        if removal.record_left {
            reported(ctx, finish_iam_removal(&self.auth, ctx, self.iam_storage_api.as_ref(), &removal.path).await);
        }
        reported(ctx, self.removed_user(ctx, removal).await).flatten()
    }

    async fn kept_removals(&self, ctx: &Ctx) -> Result<Vec<Result<KeptRemoval>>> {
        let store = self.iam_storage_api.as_any();
        if let Some(etcd_store) = store.downcast_ref::<IAMEtcdStore>() {
            return etcd_store.kept_removals(ctx).await;
        }
        store.downcast_ref::<IAMObjectStore>().expect("IAM is stored in etcd or in the object layer").kept_removals(ctx).await
    }

    async fn removed_user(&self, ctx: &Ctx, removal: &KeptRemoval) -> Result<Option<(String, RemovedUser)>> {
        let Some(rest) = removal.path.strip_prefix(IAM_CONFIG_USERS_PREFIX) else {
            return Ok(None);
        };
        let name = rest.trim_end_matches(IAM_IDENTITY_FILE).trim_end_matches('/').to_string();
        let current = load_iam_revision(ctx, self.iam_storage_api.as_ref(), &removal.path).await?;
        let recorded = &removal.removal;
        let since = if recorded.revoked_before.is_zero() { recorded.timestamp() } else { recorded.revoked_before.clone() };
        Ok(Some((name, RemovedUser { since, still_removed: current.deleted })))
    }

    // Service accounts and tokens that are older than the removal of their parent, also of a parent that was created again:
    // the original server, which knows no revocation boundary, would accept them.
    async fn remove_old_children(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, users: &HashMap<String, RemovedUser>) {
        for (user_type, prefix) in [(SVC_USER, IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX), (STS_USER, IAM_CONFIG_STS_PREFIX)] {
            for name in reported(ctx, self.stored_identity_names(ctx, prefix).await).unwrap_or_default() {
                let key = StoredIdentityKey::new(&name, user_type);
                reported(ctx, self.remove_if_old(ctx, cache, key, users).await);
            }
        }
    }

    async fn remove_if_old(
        &self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, key: StoredIdentityKey<'_>, users: &HashMap<String, RemovedUser>,
    ) -> Result<()> {
        let StoredIdentityKey { access_key, user_type } = key;
        let (child, claims_known) = self.stored_child(ctx, access_key, user_type).await?;
        let Some(parent) = users.get(&child.credentials.parent_user) else {
            return Ok(());
        };
        if child.deleted || child.updated_at.is_after(&parent.since)
            || iam_credential_survives_revocation(&child.credentials, parent.since.clone()) {
            return Ok(());
        }
        claims_known?;
        let boundary = DeletionCleanup::new(ctx, &child.credentials.parent_user, parent.since.clone()).ctx;
        self.remove_stored_child(&boundary, cache, StoredIdentityKey::new(access_key, user_type), &child).await
    }

    // The memberships of users that are still removed.
    async fn remove_old_memberships(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, users: &HashMap<String, RemovedUser>) {
        if self.get_users_sys_type() != SRV_USERS_SYS_TYPE {
            return;
        }
        for name in reported(ctx, self.stored_identity_names(ctx, IAM_CONFIG_GROUPS_PREFIX).await).unwrap_or_default() {
            self.remove_old_members(ctx, cache, &name, users).await;
        }
    }

    async fn remove_old_members(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, group: &str, users: &HashMap<String, RemovedUser>) {
        if reported(ctx, self.refresh_group(ctx, cache, group).await) != Some(true) {
            return;
        }
        for member in cache.iam_groups_map.get(group).cloned().unwrap_or_default().members {
            let Some(user) = users.get(&member).filter(|user| user.still_removed) else { continue };
            let cleanup = DeletionCleanup::new(ctx, &member, user.since.clone());
            reported(ctx, self.remove_from_stored_group(cache, group, &cleanup).await);
        }
    }
}
