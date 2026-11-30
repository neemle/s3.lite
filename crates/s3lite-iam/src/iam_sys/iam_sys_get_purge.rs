use crate::*;
use crate::prelude::*;
use crate::internal::{auth, jwt};
use crate::internal::config::identity::ldap::Config as LdapConfig;
use crate::internal::config::identity::openid;
use s3lite_types::reloc::iam::SVC_USER;
use crate::pkg::policy;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::s3_client::pkg::set;
use crate::iam_sys::iam_sys::IAMSys;
use crate::iam_sys::service_account::log_peer_failures;
use crate::iam_sys::ldap_credential_index::LdapCredentialIndex;

type DirectoryGroups = HashMap<String, set::StringSet>;
type LookupDirectoryGroups = fn(&LdapConfig, &[String], &HashMap<String, String>) -> Result<DirectoryGroups>;

impl IAMSys {
    // GetTemporaryAccount - wrapper method to get information about a temporary account
    pub async fn get_temporary_account(&self, ctx: &Ctx, access_key: &str) -> Result<(auth::Credentials, Option<policy::Policy>)> {
        self.initialized_store()?;
        let (mut identity, embedded_policy) = match self.get_temp_account(ctx, access_key).await {
            Err(error) if error.to_string() == IamError::NoSuchTempAccount.to_string() => {
                let _ = self.store().load_user_by_access_key(ctx, access_key).await; // Go ignores the returned error
                self.get_temp_account(ctx, access_key).await?
            }
            other => other?,
        };
        // Hide secret & session keys
        identity.credentials.secret_key = String::new();
        identity.credentials.session_token = String::new();
        Ok((identity.credentials, embedded_policy))
    }

    pub async fn get_temp_account(&self, _ctx: &Ctx, access_key: &str) -> Result<(UserIdentity, Option<policy::Policy>)> {
        use base64::Engine;
        let (identity, claims) = self.account_with_claims_of_kind(access_key, auth::Credentials::is_temp, IamError::NoSuchTempAccount)?;

        let mut embedded_policy: Option<policy::Policy> = None;

        let (session_policy, has_session_policy) = claims.lookup(policy::SESSION_POLICY_NAME);
        if has_session_policy {
            let policy_bytes = base64::engine::general_purpose::STANDARD.decode(&session_policy)?;
            embedded_policy = Some(policy::parse_config(&mut std::io::Cursor::new(policy_bytes))?);
        }

        Ok((identity, embedded_policy))
    }

    // getAccountWithClaims - gets information about an account with claims
    pub async fn get_account_with_claims(&self, _ctx: &Ctx, access_key: &str) -> Result<(UserIdentity, jwt::MapClaims)> {
        self.account_with_claims_of_kind(access_key, |_| true, IamError::NoSuchAccount)
    }

    pub(super) fn account_with_claims_of_kind(
        &self, access_key: &str, matches_kind: fn(&auth::Credentials) -> bool, no_such_account: IamError,
    ) -> Result<(UserIdentity, jwt::MapClaims)> {
        let (identity, found) = self.initialized_store()?.get_user(access_key);
        if !found || !matches_kind(&identity.credentials) {
            return Err(no_such_account.into());
        }

        let jwt_claims = extract_jwt_claims(&self.auth, &identity)?;

        Ok((identity, jwt_claims))
    }

    // DeleteServiceAccount - delete a service account
    pub async fn delete_service_account(&self, ctx: &Ctx, access_key: &str, notify_peers: bool) -> Result<()> {
        let (identity, found) = self.initialized_store()?.get_user(access_key);
        let (_, replicated) = iam_replication_time(ctx);
        if (!found || !identity.credentials.is_service_account()) && !replicated {
            return Ok(());
        }

        self.store().delete_user(ctx, access_key, SVC_USER).await?;

        if notify_peers && !self.has_watcher() {
            log_peer_failures(ctx, &self.auth.notification_sys().delete_service_account(ctx, access_key).await);
        }

        Ok(())
    }

    // CreateUser - create new user credentials and policy, if user already exists
    // they shall be rewritten with new inputs.
    pub async fn create_user(&self, ctx: &Ctx, access_key: &str, user_request: admin_types::AddOrUpdateUserReq) -> Result<Timestamp> {
        self.initialized_store()?;

        if !auth::is_access_key_valid(access_key) {
            return Err(anyhow::Error::new(auth::CredentialError::InvalidAccessKeyLength));
        }

        if auth::contains_reserved_chars(access_key) {
            return Err(anyhow::Error::new(auth::CredentialError::ContainsReservedChars));
        }

        if !auth::is_secret_key_valid(&user_request.secret_key) {
            return Err(anyhow::Error::new(auth::CredentialError::InvalidSecretKeyLength));
        }

        let updated_at = self.store().add_user(ctx, access_key, user_request).await?;

        self.notify_for_user(ctx, access_key, false).await;
        Ok(updated_at)
    }

    // purgeExpiredCredentialsForExternalSSO - validates if local credentials are still valid
    // by checking remote IDP if the relevant users are still active and present.
    pub async fn purge_expired_credentials_for_external_sso(&self, ctx: &Ctx) {
        self.purge_external_sso_credentials_with(ctx, async |config, role, subject| {
            Ok(config.lookup_user(role, subject).await?.enabled)
        }).await;
    }

    pub(super) async fn purge_external_sso_credentials_with(
        &self, ctx: &Ctx, lookup: impl AsyncFn(&openid::Config, &str, &str) -> Result<bool>,
    ) {
        let parent_users_map = self.store().get_all_parent_users();
        let mut expired_users: Vec<String> = Vec::new();
        for (parent_user, parent_info) in parent_users_map.iter() {
            // There are multiple role ARNs for parent user only when there
            // are multiple openid provider configurations with the same ID
            // provider. We lookup the provider associated with some one of
            // the roleARNs to check if the user still exists. If they don't
            // we can safely remove credentials for this parent user
            // associated with any of the provider configurations.
            //
            // A user that comes from a policy claim based openid provider is
            // mapped to the dummy roleARN: get_parent_users always maps at
            // least one roleARN to a parent user.
            let role_arn = parent_info.role_arns.to_slice().swap_remove(0);
            let open_id_config = self.open_id_config.read().duplicate();
            let enabled = match lookup(&open_id_config, &role_arn, &parent_info.sub_claim_value).await {
                Ok(enabled) => enabled,
                Err(error) => {
                    iam_log_if(&GLOBAL_CONTEXT, Some(&error), &[]);
                    continue;
                }
            };
            // If user is set to "disabled", we will remove them
            // subsequently.
            if !enabled {
                expired_users.push(parent_user.clone());
            }
        }

        // Keep failed revocations visible so the next purge can retry.
        iam_log_if(ctx, self.store().delete_users(ctx, expired_users.clone()).await.err().as_ref(), &[]);
    }

    // purgeExpiredCredentialsForLDAP - validates if local credentials are still
    // valid by checking LDAP server if the relevant users are still present.
    pub async fn purge_expired_credentials_for_ldap(&self, ctx: &Ctx) {
        self.purge_ldap_credentials_with(ctx, LdapConfig::get_non_eligible_user_dist_names).await;
    }

    pub(super) async fn purge_ldap_credentials_with(
        &self,
        ctx: &Ctx,
        lookup: fn(&LdapConfig, &[String]) -> Result<Vec<String>>,
    ) {
        let parent_users = self.store().get_all_parent_users();
        let mut all_dist_names: Vec<String> = Vec::new();
        for (parent_user, parent_info) in parent_users.iter() {
            if !self.ldap_config.read().is_ldap_user_dn(parent_user) {
                continue;
            }

            if !parent_info.sub_claim_value.is_empty() {
                // we need to ask LDAP about the actual user DN not normalized DN.
                all_dist_names.push(parent_info.sub_claim_value.clone());
            } else {
                all_dist_names.push(parent_user.clone());
            }
        }

        let expired_users = match lookup(&self.ldap_config.read(), &all_dist_names) {
            Ok(names) => names,
            Err(error) => {
                // Log and return on error - perhaps it'll work the next time.
                iam_log_if(&GLOBAL_CONTEXT, Some(&error), &[]);
                return;
            }
        };

        // Keep failed revocations visible so the next purge can retry.
        iam_log_if(ctx, self.store().delete_users(ctx, expired_users.clone()).await.err().as_ref(), &[]);
    }

    // updateGroupMembershipsForLDAP - updates the list of groups associated with the credential.
    pub async fn update_group_memberships_for_ldap(&self, ctx: &Ctx) {
        self.update_ldap_group_memberships_with(ctx, LdapConfig::lookup_group_memberships).await;
    }

    pub(super) async fn update_ldap_group_memberships_with(&self, ctx: &Ctx, lookup: LookupDirectoryGroups) {
        // 1. Collect all LDAP users with active creds.
        let index = self.index_ldap_credentials(&self.store().get_sts_and_service_accounts());

        // 2. Query LDAP server for groups of the LDAP users collected.
        let updated_groups = match lookup(&self.ldap_config.read(), &index.actual_dns, &index.username_by_actual_dn) {
            Ok(groups) => groups,
            Err(error) => {
                // Log and return on error - perhaps it'll work the next time.
                iam_log_if(&GLOBAL_CONTEXT, Some(&error), &[]);
                return;
            }
        };

        // 3. Update creds for those users whose groups are changed
        for actual_dn in index.actual_dns.iter() {
            let current_groups = updated_groups.get(actual_dn).cloned().unwrap_or_default();
            let parent_user = index.parent_by_actual_dn.get(actual_dn).cloned().unwrap_or_default();
            for cred in index.credentials_by_parent.get(&parent_user).cloned().unwrap_or_default().iter() {
                self.refresh_credential_groups(ctx, cred, &current_groups).await;
            }
        }
    }

    // Groups the LDAP user is a member of now, for one of its credentials whose groups differ.
    pub(super) async fn refresh_credential_groups(&self, ctx: &Ctx, cred: &auth::Credentials, current_groups: &set::StringSet) {
        if set::create_string_set(&cred.groups).equals(current_groups) {
            // No change to groups memberships for this
            // credential.
            return;
        }

        // Only the groups change, on the credential as it is stored now:
        // cred is a snapshot from before the lookup, and a rotation, an
        // edit or a deletion since then must stand.
        if let Err(error) = self.store().refresh_user_groups(ctx, cred.clone(), current_groups.to_slice()).await {
            // Log and continue error - perhaps it'll work the next time.
            iam_log_if(&GLOBAL_CONTEXT, Some(&error), &[]);
        }
    }

    // Groups the unexpired STS and service account credentials of LDAP users by parent user.
    pub(super) fn index_ldap_credentials(&self, all_creds: &[auth::Credentials]) -> LdapCredentialIndex {
        let mut index = LdapCredentialIndex::default();
        for cred in all_creds.iter() {
            // Expired credentials don't need parent user updates.
            if cred.is_expired() {
                continue;
            }

            if !self.ldap_config.read().is_ldap_user_dn(&cred.parent_user) {
                continue;
            }

            // Check if this is the first time we are
            // encountering this LDAP user.
            if !index.credentials_by_parent.contains_key(&cred.parent_user) && !self.register_ldap_user(&mut index, cred) {
                continue;
            }
            index.credentials_by_parent.entry(cred.parent_user.clone()).or_default().push(cred.clone());
        }
        index
    }

    // Collects the LDAP user of a credential, from the names its session token carries; false when they are missing.
    pub(super) fn register_ldap_user(&self, index: &mut LdapCredentialIndex, cred: &auth::Credentials) -> bool {
        // Try to find the ldapUsername for this
        // parentUser by extracting JWT claims
        let Some((ldap_username, ldap_actual_dn)) = self.ldap_user_names(cred) else {
            return false;
        };
        index.register_user(&cred.parent_user, ldap_username, ldap_actual_dn);
        true
    }
}

#[cfg(test)]
#[path = "account_kind_tests.rs"]
mod account_kind_tests;
