use crate::*;
use crate::prelude::*;
use crate::internal::auth;
use s3lite_types::reloc::iam::SRV_USERS_SYS_TYPE;
use crate::pkg::ldap;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::s3_client::pkg::set;
use std::collections::HashMap;
use crate::iam_sys::iam_sys::IAMSys;
use crate::iam_sys::service_account::{join_errors, log_peer_failures, zero_time};
use crate::iam_sys::keypair_normalizer::KeypairNormalizer;
use crate::iam_sys::mapping_import::MappingImport;

impl IAMSys {
    // The LDAP user name and actual DN a credential's session token carries; None when the token or the names are missing.
    pub(super) fn ldap_user_names(&self, cred: &auth::Credentials) -> Option<(String, String)> {
        if cred.session_token.is_empty() {
            return None;
        }

        let jwt_claims = if cred.is_service_account() {
            auth::extract_claims(&cred.session_token, &cred.secret_key)
                .or_else(|_| auth::extract_claims(&cred.session_token, &self.auth.active_cred().read().secret_key))
        } else {
            let secret_key = get_token_signing_key(&self.auth).ok()?;
            auth::extract_claims(&cred.session_token, &secret_key)
        };
        // skip this cred - session token seems invalid
        let jwt_claims = jwt_claims.ok()?;

        let (ldap_username, has_username) = jwt_claims.lookup(LDAP_USER_N);
        let (ldap_actual_dn, has_actual_dn) = jwt_claims.lookup(LDAP_ACTUAL_USER);
        // skip this cred - we dont have the username info needed
        (has_username && has_actual_dn).then_some((ldap_username, ldap_actual_dn))
    }
}

impl IAMSys {
    // NormalizeLDAPAccessKeypairs - normalize the access key pairs (service
    // accounts) for LDAP users. This normalizes the parent user and the group names
    // whenever the parent user parses validly as a DN.
    pub async fn normalize_ldap_access_keypairs(&self, _ctx: &Ctx, access_key_map: &mut HashMap<String, admin_types::SRSvcAccCreate>) -> (Vec<String>, Option<Error>) {
        let ldap_config = self.ldap_config.read();
        let mut connection = match ldap_config.ldap.open_connection() {
            Ok(connection) => connection,
            Err(error) => return (Vec::new(), Some(error)),
        };
        let _connection_guard = scopeguard::guard((), |_| {}); // defer conn.Close() (closed on drop)

        // Bind to the lookup user account
        if let Err(error) = ldap_config.ldap.lookup_bind(&mut connection) {
            return (Vec::new(), Some(error));
        }

        let mut normalizer = KeypairNormalizer { ldap_config: &ldap_config, connection, collected_errors: Vec::new(), skipped_access_keys: Vec::new(), updated_requests: HashMap::new() };
        for (access_key, create_request) in access_key_map.iter() {
            normalizer.normalize(access_key, create_request);
        }
        let KeypairNormalizer { collected_errors, skipped_access_keys, updated_requests, .. } = normalizer;

        // if there are any errors, return a collected error.
        if !collected_errors.is_empty() {
            return (skipped_access_keys, Some(anyhow!("errors validating LDAP DN: {}", join_errors(&collected_errors))));
        }

        // Replace the map values with the updated ones
        access_key_map.extend(updated_requests);

        (skipped_access_keys, None)
    }

    pub async fn get_stored_ldap_policy_mapping_keys(&self, _ctx: &Ctx, is_group: bool) -> set::StringSet {
        let mut entity_keys_in_storage = set::new_string_set();
        let store = self.store();
        let cache = store.rlock();
        let cached_policy_map = if is_group { &cache.iam_group_policy_map } else { &cache.iam_sts_policy_map };
        for (key, _mapped_policy) in snapshot(cached_policy_map) {
            entity_keys_in_storage.add_entry(key);
        }
        drop(cache);

        entity_keys_in_storage
    }

    // NormalizeLDAPMappingImport - validates the LDAP policy mappings. Keys in the
    // given map may not correspond to LDAP DNs - these keys are ignored.
    //
    // For validated mappings, it updates the key in the given map to be in
    // normalized form.
    pub async fn normalize_ldap_mapping_import(&self, ctx: &Ctx, is_group: bool,
        policy_map: &mut HashMap<String, MappedPolicy>,
    ) -> Result<Vec<String>> {
        let (normalized_dn_keys_map, skipped) = self.collect_normalized_dn_keys(is_group, policy_map)?;

        let stored_keys = self.get_stored_ldap_policy_mapping_keys(ctx, is_group).await;
        let mut import = MappingImport { iam: self, ctx, is_group, stored_keys, policy_map };
        for (normalized_key, original_keys) in normalized_dn_keys_map.iter() {
            import.normalize_key(normalized_key, original_keys).await?;
        }
        Ok(skipped)
    }

    // Maps each key that corresponds to an LDAP DN and exists in the LDAP server to the keys it normalizes from, plus
    // the keys that are DNs but are not valid entries under a base DN.
    pub(super) fn collect_normalized_dn_keys(&self, is_group: bool, policy_map: &HashMap<String, MappedPolicy>) -> Result<(HashMap<String, Vec<String>>, Vec<String>)> {
        // map of normalized DN keys to original keys.
        let mut normalized_dn_keys_map: HashMap<String, Vec<String>> = HashMap::new();
        let mut collected_errors: Vec<Error> = Vec::new();
        let mut skipped: Vec<String> = Vec::new();
        let ldap_config = self.ldap_config.read();
        let mut connection = ldap_config.ldap.open_connection()?;
        // defer conn.Close() (closed on drop)

        // Bind to the lookup user account
        ldap_config.ldap.lookup_bind(&mut connection)?;

        // We map keys that correspond to LDAP DNs and validate that they exist in
        // the LDAP server.
        for key in policy_map.keys() {
            if ldap::normalize_dn(key).is_err() {
                // not a valid DN, ignore.
                continue;
            }
            let validated = if is_group { ldap_config.get_validated_group_dn(Some(&mut connection), key) } else { ldap_config.get_validated_user_dn(&mut connection, key) };
            match validated {
                Err(error) => collected_errors.push(anyhow!("could not validate `{key}` exists in LDAP directory: {error}")),
                Ok((Some(validated_dn), true)) if &validated_dn.norm_dn != key => normalized_dn_keys_map.entry(validated_dn.norm_dn).or_default().push(key.clone()),
                Ok((Some(_), true)) => {}
                Ok(_) => skipped.push(key.clone()),
            }
        }

        // if there are any errors, return a collected error.
        if !collected_errors.is_empty() {
            return Err(anyhow!("errors validating LDAP DN: {}", join_errors(&collected_errors)));
        }
        Ok((normalized_dn_keys_map, skipped))
    }

    // CheckKey validates the incoming accessKey
    pub async fn check_key(&self, ctx: &Ctx, access_key: &str) -> Result<(UserIdentity, bool)> {
        if !self.initialized() {
            return Ok((UserIdentity::default(), false));
        }

        if access_key == self.auth.active_cred().read().access_key {
            return Ok((new_user_identity(self.auth.active_cred().read().clone()), true));
        }

        let mut load_error: Option<Error> = None;
        let mut load_user_called = false;
        if !self.config_loaded.is_cancelled() {
            load_error = self.store().load_user_by_access_key(ctx, access_key).await.err();
            load_user_called = true;
        }

        let (mut user, mut found) = self.store().get_user(access_key);
        if !found && !load_user_called {
            load_error = self.store().load_user_by_access_key(ctx, access_key).await.err();
            load_user_called = true;

            (user, found) = self.store().get_user(access_key);
        }

        if !found && load_user_called && load_error.is_some() {
            iam_log_once_if(ctx, load_error.as_ref(), access_key, &[]);

            // return 503 to application
            return Err(IamError::IAMNotInitialized.into());
        }

        let valid = found && user.credentials.is_valid();
        Ok((user, valid))
    }

    // GetUser - get user credentials
    pub async fn get_user(&self, ctx: &Ctx, access_key: &str) -> (UserIdentity, bool) {
        match self.check_key(ctx, access_key).await {
            Ok((user, valid)) => (user, valid),
            Err(_) => (UserIdentity::default(), false),
        }
    }

    // Notify all other s3.lite peers to load group.
    pub async fn notify_for_group(&self, ctx: &Ctx, group: &str) {
        if !self.has_watcher() {
            log_peer_failures(ctx, &self.auth.notification_sys().load_group(ctx, group).await);
        }
    }

    // AddUsersToGroup - adds users to a group, creating the group if
    // needed. No error if user(s) already are in the group.
    pub async fn add_users_to_group(&self, ctx: &Ctx, group: &str, members: Vec<String>) -> Result<Timestamp> {
        self.initialized_store()?;

        if auth::contains_reserved_chars(group) {
            return Err(IamError::GroupNameContainsReservedChars.into());
        }

        let updated_at = self.store().add_users_to_group(ctx, group, members).await?;

        self.notify_for_group(ctx, group).await;
        Ok(updated_at)
    }

    // RemoveUsersFromGroup - remove users from group. If no users are
    // given, and the group is empty, deletes the group as well.
    pub async fn remove_users_from_group(&self, ctx: &Ctx, group: &str, members: Vec<String>) -> (Timestamp, Result<()>) {
        if !self.initialized() {
            return (zero_time(), Err(PeerError::ServerNotInitialized.into()));
        }

        if *self.users_sys_type.read() != SRV_USERS_SYS_TYPE {
            return (zero_time(), Err(IamError::IAMActionNotAllowed.into()));
        }

        let removal = self.store().remove_users_from_group(ctx, group, members).await;
        let updated_at = removal.as_ref().map_or_else(|_| zero_time(), std::clone::Clone::clone);
        let error = removal.map(|_| ());
        if let Err(failure) = &error
            && s3lite_errkit::find::<_, IamCommittedCleanupError>(failure).is_none() {
                return (updated_at, error);
            }
        self.notify_for_group(ctx, group).await;
        (updated_at, error)
    }

    // SetGroupStatus - enable/disabled a group
    pub async fn set_group_status(&self, ctx: &Ctx, group: &str, enabled: bool) -> Result<Timestamp> {
        self.initialized_store()?;

        if *self.users_sys_type.read() != SRV_USERS_SYS_TYPE {
            return Err(IamError::IAMActionNotAllowed.into());
        }

        let updated_at = self.store().set_group_status(ctx, group, enabled).await?;

        self.notify_for_group(ctx, group).await;
        Ok(updated_at)
    }

    // GetGroupDescription - builds up group description
    pub async fn get_group_description(&self, group: &str) -> Result<admin_types::GroupDesc> {
        self.initialized_store()?.get_group_description(group).await
    }
}
