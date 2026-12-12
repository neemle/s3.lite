use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::{
    GroupInfo, UserIdentity, get_mapped_policy_path,
    get_user_identity_path, new_mapped_policy, new_user_identity,
};
use s3lite_ports::cmd::iam_cache::{IamCache, IamMappingLoader};
use crate::ports::iam::MappedPolicyKey;
use s3lite_time::Timestamp;
use crate::internal::auth;
use crate::iam_store::iam_format_policy_cache::filter_policies;
use crate::iam_store::iam_store_sys::IAMStoreSys;
use crate::iam_store::iam_write_guard::IamWriteGuard;
use crate::iam_store::group_member_removal::GroupMemberRemoval;
use crate::iam_store::identity_table::IdentityTable;
use crate::iam_store::deletion_cleanup::DeletionCleanup;
use crate::iam_store::stored_identity_key::StoredIdentityKey;

#[cfg(test)]
#[path = "forget_delete_tests.rs"]
mod forget_delete_tests;

impl IAMStoreSys {
    // UserNotificationHandler - handles updating a user/STS account/service account
    // from storage.
    pub async fn user_notification_handler(&self, ctx: &Ctx, access_key: &str, user_type: IAMUserType) -> Result<()> {
        if access_key.is_empty() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let mut cache = self.lock().await;

        let identities: &mut HashMap<String, UserIdentity> = match user_type {
            STS_USER => &mut cache.iam_sts_accounts_map,
            _ => &mut cache.iam_users_map,
        };
        match self.load_user(ctx, access_key, user_type, identities).await {
            Ok(()) => {}
            Err(error) if s3lite_errkit::has(&error, &IamError::NoSuchUser) => {
                // User was deleted - we update the cache.
                identities.remove(access_key);

                self.forget_deleted_user(ctx, &mut cache, access_key, user_type).await;
                // Since cache was updated, we update the timestamp.
                cache.updated_at = Timestamp::now();
                return Ok(());
            }
            Err(error) => return Err(error),
        }

        let credentials = identities.get(access_key).cloned().unwrap_or_default().credentials;
        let loaded = self.load_policy_mapping_of_user(ctx, &cache, StoredIdentityKey::new(access_key, user_type), &credentials).await;
        // Since cache was updated, we update the timestamp.
        cache.updated_at = Timestamp::now();
        // Ignore policy not mapped error
        match loaded {
            Err(error) if !s3lite_errkit::has(&error, &IamError::NoSuchPolicy) => Err(error),
            _ => Ok(()),
        }
    }

    // Drops what a deleted user left in the cache: group memberships, derived credentials and the policy mapping.
    pub(super) async fn forget_deleted_user(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, access_key: &str, user_type: IAMUserType) {
        // 1. Start with updating user-group memberships
        if self.get_users_sys_type() == SRV_USERS_SYS_TYPE {
            self.remove_from_member_groups(ctx, cache, access_key).await;
        }

        // 2. Remove any derived credentials from memory
        if user_type == REG_USER {
            cache.iam_users_map.retain(|_, identity| !(identity.credentials.is_service_account() && identity.credentials.parent_user == access_key));
            cache.iam_sts_accounts_map.retain(|_, identity| identity.credentials.parent_user != access_key);
        }

        // 3. Delete any mapped policy
        cache.iam_user_policy_map.remove(access_key);
    }

    // Takes the user out of every group it was a member of (in the cache only).
    pub(super) async fn remove_from_member_groups(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, access_key: &str) {
        let member_of = cache.iam_user_group_memberships.get(access_key).cloned().unwrap_or_default().to_slice();
        let removed_member = [access_key.to_string()];
        for group in &member_of {
            // A change of the cache alone fails for a group that is gone already, which is what the change wants.
            let _ = self.remove_members_from_group(ctx, cache, GroupMemberRemoval::new(group, &removed_member, true)).await;
        }
    }

    // Loads the policy mapping that governs a user of the given type from storage into the cache.
    pub(super) async fn load_policy_mapping_of_user(&self, ctx: &Ctx, cache: &IamCache, user: StoredIdentityKey<'_>, credentials: &auth::Credentials) -> Result<()> {
        let StoredIdentityKey { access_key, user_type } = user;
        match user_type {
            // For STS accounts a policy is mapped to the parent user (if a mapping exists).
            STS_USER => self.load_mapped_policy(ctx, MappedPolicyKey { name: &credentials.parent_user, user_type, is_group: false }, &cache.iam_sts_policy_map).await,
            SVC_USER => {
                // For service accounts, the parent may be a regular (internal) IDP
                // user or a "virtual" user (parent of an STS account).
                //
                // If parent is a regular user => policy mapping is done on that parent itself.
                //
                // If parent is "virtual" => policy mapping is done on the virtual
                // parent and that virtual parent is an stsUser.
                //
                // To load the appropriate mapping, we check the parent user type.
                if cache.iam_users_map.contains_key(&credentials.parent_user) {
                    self.load_mapped_policy(ctx, MappedPolicyKey { name: &credentials.parent_user, user_type: REG_USER, is_group: false }, &cache.iam_user_policy_map).await
                } else {
                    self.load_mapped_policy(ctx, MappedPolicyKey { name: &credentials.parent_user, user_type: STS_USER, is_group: false }, &cache.iam_sts_policy_map).await
                }
            }
            // For regular users, we load the mapped policy.
            REG_USER => self.load_mapped_policy(ctx, MappedPolicyKey { name: access_key, user_type, is_group: false }, &cache.iam_user_policy_map).await,
            // This is just to ensure that we have covered all cases for new
            // code in future.
            _ => panic!("unknown user type"),
        }
    }

    // DeleteUser - deletes a user from storage and cache. This only used with
    // long-term users and service accounts, not STS.
    pub async fn delete_user(&self, ctx: &Ctx, access_key: &str, user_type: IAMUserType) -> Result<()> {
        if access_key.is_empty() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }
        let mut cache = self.lock().await;

        let (identity, retained) = self.commit_user_deletion(ctx, &mut cache, access_key, user_type).await?;
        if retained {
            cache.iam_users_map.insert(access_key.to_string(), identity.clone());
        } else {
            cache.iam_users_map.remove(access_key);
            cache.iam_sts_accounts_map.remove(access_key);
        }
        cache.updated_at = Timestamp::now();
        self.forget_in_flight(access_key);
        let boundary = if identity.revoked_before.is_zero() { identity.updated_at.clone() } else { identity.revoked_before.clone() };

        // Membership is derived from the grant and parent revocation versions.
        // Do not rewrite a whole group as a side effect of deleting one member.
        let groups_snapshot: Vec<(String, GroupInfo)> = cache.iam_groups_map.iter().map(|(group, group_info)| (group.clone(), group_info.clone())).collect();
        for (group, group_info) in &groups_snapshot {
            cache.remove_group_from_memberships_map(group);
            cache.update_group_memberships_map(group, Some(group_info));
        }

        let mut cleanup = DeletionCleanup::new(ctx, access_key, boundary);
        self.clean_up_after_user_deletion(&mut cache, user_type, &mut cleanup).await;
        if let Some(error) = s3lite_errkit::ErrorSet::join(cleanup.failures) {
            return Err(IamCommittedCleanupError { err: error, retained }.into());
        }
        if retained {
            return Err(anyhow::Error::new(IamRevisionError::RevocationRetained));
        }
        Ok(())
    }

    // The identity record is the commit point. A failure in later cleanup
    // cannot undo its durable revocation or resurrect old dependent grants.
    // Returns the committed identity and whether the revocation was retained instead of deleting the record.
    pub(super) async fn commit_user_deletion(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, access_key: &str, user_type: IAMUserType) -> Result<(UserIdentity, bool)> {
        if user_type != REG_USER {
            let mut identity = UserIdentity { version: 1, deleted: true, ..Default::default() };
            self.save_user_identity(ctx, cache, StoredIdentityKey::new(access_key, user_type), &mut identity).await?;
            return Ok((identity, false));
        }
        let mut revocation = IamUserRevocation::default();
        let saved = self.save_iam_revision(ctx, cache, IamRevisionTarget { path: &get_user_identity_path(access_key, user_type), opts: vec![] }, &mut revocation).await;
        let retained = matches!(&saved, Err(error) if s3lite_errkit::has(error, &IamRevisionError::RevocationRetained));
        if let Err(error) = saved
            && !retained {
                return Err(error);
            }
        Ok((revocation.user_identity.clone(), retained))
    }

    // Stops the in-flight lookups of the key (they would resurrect a deleted identity).
    pub fn forget_in_flight(&self, key: &str) {
        if let Some(group) = &self.group {
            group.forget(key);
        }
    }

    // The cleanup after a committed deletion: derived credentials and the policy mapping of the user.
    pub(super) async fn clean_up_after_user_deletion(&self, cache: &mut IamWriteGuard<'_>, user_type: IAMUserType, cleanup: &mut DeletionCleanup<'_>) {
        if user_type == REG_USER {
            if self.removals_are_real() {
                self.remove_from_group_records(cache, cleanup).await;
            }
            for table in [IdentityTable::UsersAndServiceAccounts, IdentityTable::StsAccounts] {
                self.delete_derived_credentials(cache, table, cleanup).await;
            }
        }
        // A mapping newer than the revocation is an explicit new grant. Keep it.
        if user_type != STS_USER {
            // STS policies belong to the parent, not each random token key.
            let deleted = self.delete_mapped_policy(&cleanup.ctx, cache, MappedPolicyKey { name: cleanup.access_key, user_type, is_group: false }).await;
            cleanup.record(deleted);
        }
        if cache.iam_user_policy_map.get(cleanup.access_key).is_some_and(|mapped_policy| !mapped_policy.updated_at.is_after(&cleanup.boundary)) {
            cache.iam_user_policy_map.remove(cleanup.access_key);
        }
    }

    // Deletes the credentials of the table that derive from the deleted user and were not granted after its revocation.
    pub(super) async fn delete_derived_credentials(&self, cache: &mut IamWriteGuard<'_>, table: IdentityTable, cleanup: &mut DeletionCleanup<'_>) {
        let snapshot: Vec<(String, UserIdentity)> = table.of(cache).iter().map(|(key, identity)| (key.clone(), identity.clone())).collect();
        for (key, child) in snapshot {
            if child.credentials.parent_user != cleanup.access_key || iam_credential_survives_revocation(&child.credentials, cleanup.boundary.clone()) {
                continue;
            }
            table.of(cache).remove(&key);
            self.forget_in_flight(&key);
            // The durable parent boundary suffices for STS. Avoid one
            // permanent tombstone per short-lived random access key. The original server knows no boundary: where it
            // reads the store too, the token record is removed as well.
            let service_account = child.credentials.is_service_account() && !child.credentials.is_temp();
            if service_account || (child.credentials.is_temp() && self.removals_are_real()) {
                let (child_ctx, _) = iam_child_deletion_context(cleanup.ctx.clone(), &child);
                let user_type = if service_account { SVC_USER } else { STS_USER };
                let deleted = self.delete_user_identity(&child_ctx, cache, &key, user_type).await;
                cleanup.record(deleted);
            }
        }
    }

    // SetTempUser - saves temporary (STS) credential to storage and cache. If a
    // policy name is given, it is associated with the parent user specified in the
    // credential.
    pub async fn set_temp_user(&self, ctx: &Ctx, access_key: &str, credentials: auth::Credentials, policy_name: &str) -> Result<Timestamp> {
        if access_key.is_empty() || !credentials.is_temp() || credentials.is_expired() || credentials.parent_user.is_empty() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let ttl = credentials.expiration.saturating_duration_since(&utc_now()).as_secs_f64() as i64;

        let mut cache = self.lock().await;

        self.check_iam_revision(ctx, &mut cache, &get_user_identity_path(access_key, STS_USER), false).await?;
        let mut identity = new_user_identity(credentials.clone());
        let claims = extract_jwt_claims(&self.auth, &identity)?;
        identity.credentials.claims = claims.map().into_iter().collect();
        self.check_iam_parent_revision(ctx, &mut cache, &identity.credentials).await?;

        if !policy_name.is_empty() {
            let mut mapped_policy = new_mapped_policy(policy_name);
            let (_, combined_policy_stmt) = filter_policies(&cache, &mapped_policy.policies, "");

            if combined_policy_stmt.is_blank() {
                return Err(anyhow!("specified policy {}, not found {}", policy_name, IamError::NoSuchPolicy.to_string()));
            }

            let mapping_path = get_mapped_policy_path(&credentials.parent_user, STS_USER, false);
            self.save_iam_revision(ctx, &mut cache, IamRevisionTarget { path: &mapping_path, opts: vec![Options { ttl }] }, &mut mapped_policy).await?;

            cache.iam_sts_policy_map.insert(credentials.parent_user.clone(), mapped_policy);
        }

        let identity_path = get_user_identity_path(access_key, STS_USER);
        self.save_iam_revision(ctx, &mut cache, IamRevisionTarget { path: &identity_path, opts: vec![Options { ttl }] }, &mut identity).await?;

        cache.iam_sts_accounts_map.insert(access_key.to_string(), identity.clone());
        cache.updated_at = Timestamp::now();

        Ok(identity.updated_at.clone())
    }
}
