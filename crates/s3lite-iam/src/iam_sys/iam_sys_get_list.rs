use crate::*;
use crate::prelude::*;
use crate::internal::auth;
use s3lite_types::reloc::iam::{
    NewServiceAccountOpts, SRV_USERS_SYS_TYPE,
    UpdateServiceAccountOpts,
};
use crate::pkg::policy;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use chrono::Utc;
use crate::admin_types;
use crate::internal::config::identity::ldap::Config as LdapConfig;
use crate::pkg::ldap;
use crate::s3_client::pkg::set;
use std::collections::HashMap;
use crate::iam_sys::iam_sys::IAMSys;
use crate::iam_sys::service_account::{add_snapshot_claims, log_peer_failures, new_service_account_credentials, service_account_policy_claims, validate_new_service_account};

type QueryLdapUser = fn(&LdapConfig, &str) -> Result<Option<(ldap::DNSearchResult, Vec<String>)>>;
type QueryLdapGroup = fn(
    &LdapConfig, Option<&mut ldap::Conn>, &str,
) -> Result<(Option<ldap::DNSearchResult>, bool)>;

pub(super) struct LdapQueryLookups {
    pub(super) user: QueryLdapUser,
    pub(super) group: QueryLdapGroup,
}

const LIVE_LDAP_QUERY: LdapQueryLookups = LdapQueryLookups {
    user: LdapConfig::get_validated_dn_with_groups,
    group: LdapConfig::get_validated_group_dn,
};

impl IAMSys {
    // createCleanEntitiesQuery - maps users to their groups and normalizes user or group DNs if ldap.
    pub async fn create_clean_entities_query(&self, query: &admin_types::PolicyEntitiesQuery, ldap: bool) -> CleanEntitiesQuery {
        self.clean_entities_query_with(query, ldap.then_some(&LIVE_LDAP_QUERY)).await
    }

    async fn clean_entities_query_with(
        &self,
        query: &admin_types::PolicyEntitiesQuery,
        lookups: Option<&LdapQueryLookups>,
    ) -> CleanEntitiesQuery {
        let mut clean_query = CleanEntitiesQuery {
            users: HashMap::new(),
            groups: set::create_string_set(&query.groups),
            policies: set::create_string_set(&query.policy),
        };

        if let Some(lookups) = lookups {
            self.normalize_ldap_users(query, &mut clean_query, lookups.user);
            self.normalize_ldap_groups(query, &mut clean_query, lookups.group);
        } else {
            for user in query.users.iter() {
                let member_of = self.store().get_user_info(user).await.ok().map(|info| set::create_string_set(&info.member_of));
                clean_query.users.insert(user.clone(), member_of);
            }
        }
        clean_query
    }

    // Validate and normalize users, then fetch and normalize their groups
    // Also include unvalidated users for backward compatibility.
    fn normalize_ldap_users(
        &self,
        query: &admin_types::PolicyEntitiesQuery,
        clean_query: &mut CleanEntitiesQuery,
        lookup: QueryLdapUser,
    ) {
        for user in query.users.iter() {
            let validated = lookup(&self.ldap_config.read(), user);
            if let Ok(Some((lookup_result, actual_groups))) = validated {
                // duplicates can be overwritten, fetched groups should be identical.
                let groups = set::create_string_set(&actual_groups);
                clean_query.users.insert(lookup_result.norm_dn, Some(groups));
            }
            // Search for non-normalized DN as well for backward compatibility.
            if !clean_query.users.contains_key(user) {
                clean_query.users.insert(user.clone(), None);
            }
        }
    }

    // Validate and normalize groups.
    fn normalize_ldap_groups(
        &self,
        query: &admin_types::PolicyEntitiesQuery,
        clean_query: &mut CleanEntitiesQuery,
        lookup: QueryLdapGroup,
    ) {
        for group in query.groups.iter() {
            if let Ok((Some(lookup_result), true)) = lookup(&self.ldap_config.read(), None, group) {
                clean_query.groups.add_entry(&lookup_result.norm_dn);
            }
        }
    }

    // QueryLDAPPolicyEntities - queries policy associations for LDAP users/groups/policies.
    pub async fn query_ldap_policy_entities(
        &self, ctx: &Ctx, query: admin_types::PolicyEntitiesQuery,
    ) -> Result<admin_types::PolicyEntitiesResult> {
        self.query_ldap_policy_entities_with(ctx, query, &LIVE_LDAP_QUERY).await
    }

    pub(super) async fn query_ldap_policy_entities_with(
        &self,
        ctx: &Ctx,
        query: admin_types::PolicyEntitiesQuery,
        lookups: &LdapQueryLookups,
    ) -> Result<admin_types::PolicyEntitiesResult> {
        self.initialized_store()?;

        if !self.ldap_config.read().enabled() {
            return Err(IamError::IAMActionNotAllowed.into());
        }

        self.await_config_loaded(ctx).await?;
        let clean_query = self.clean_entities_query_with(&query, Some(lookups)).await;
        let mut entities = self.store().list_policy_mappings(clean_query,
            Some(&|dn: &str| self.ldap_config.read().is_ldap_user_dn(dn)),
            Some(&|dn: &str| self.ldap_config.read().is_ldap_group_dn(dn)),
            Some(&|dn: &str| self.ldap_config.read().decode_dn(dn))).await;
        entities.timestamp = utc_now();
        Ok(entities)
    }

    // IsTempUser - returns if given key is a temporary user and parent user.
    pub fn is_temp_user(&self, name: &str) -> Result<(bool, String)> {
        self.parent_user_if(name, auth::Credentials::is_temp)
    }

    // IsServiceAccount - returns if given key is a service account
    pub fn is_service_account(&self, name: &str) -> Result<(bool, String)> {
        self.parent_user_if(name, auth::Credentials::is_service_account)
    }

    // Whether the named user's credentials satisfy `kind`, with the parent user when they do.
    pub(super) fn parent_user_if(&self, name: &str, kind: fn(&auth::Credentials) -> bool) -> Result<(bool, String)> {
        let (user, found) = self.initialized_store()?.get_user(name);
        if !found {
            return Err(IamError::NoSuchUser.into());
        }
        let cred = user.credentials;
        if kind(&cred) {
            return Ok((true, cred.parent_user));
        }

        Ok((false, String::new()))
    }

    // GetUserInfo - get info on a user.
    pub async fn get_user_info(&self, ctx: &Ctx, name: &str) -> Result<admin_types::UserInfo> {
        let store = self.initialized_store()?;

        let mut load_user_called = false;
        if !self.config_loaded.is_cancelled() {
            let _ = store.load_user_by_access_key(ctx, name).await; // Go ignores the returned error
            load_user_called = true;
        }

        let mut user_info = store.get_user_info(name).await;
        if let Err(error) = &user_info
            && s3lite_errkit::has(error, &IamError::NoSuchUser) && !load_user_called {
                let _ = store.load_user_by_access_key(ctx, name).await; // Go ignores the returned error
                user_info = store.get_user_info(name).await;
            }
        user_info
    }

    // QueryPolicyEntities - queries policy associations for builtin users/groups/policies.
    pub async fn query_policy_entities(&self, ctx: &Ctx, query: admin_types::PolicyEntitiesQuery) -> Result<admin_types::PolicyEntitiesResult> {
        self.initialized_store()?;

        self.await_config_loaded(ctx).await?;
        let clean_query = self.create_clean_entities_query(&query, false).await;
        let ldap_enabled = self.ldap_config.read().enabled();
        let user_filter = |dn: &str| -> bool { !self.ldap_config.read().is_ldap_user_dn(dn) };
        let group_filter = |dn: &str| -> bool { !self.ldap_config.read().is_ldap_group_dn(dn) };
        let user_predicate: Option<&(dyn Fn(&str) -> bool + Send + Sync)> = if ldap_enabled { Some(&user_filter) } else { None };
        let group_predicate: Option<&(dyn Fn(&str) -> bool + Send + Sync)> = if ldap_enabled { Some(&group_filter) } else { None };
        let mut entities = self.store().list_policy_mappings(clean_query, user_predicate, group_predicate, None).await;
        entities.timestamp = utc_now();
        Ok(entities)
    }

    // SetUserStatus - sets current user status, supports disabled or enabled.
    pub async fn set_user_status(&self, ctx: &Ctx, access_key: &str, status: admin_types::AccountStatus) -> Result<Timestamp> {
        self.initialized_store()?;

        if *self.users_sys_type.read() != SRV_USERS_SYS_TYPE.get() {
            return Err(IamError::IAMActionNotAllowed.into());
        }

        let updated_at = self.store().set_user_status(ctx, access_key, status).await?;

        self.notify_for_user(ctx, access_key, false).await;
        Ok(updated_at)
    }

    pub async fn notify_for_service_account(&self, ctx: &Ctx, access_key: &str) {
        // Notify all other s3.lite peers to reload the service account
        if !self.has_watcher() {
            log_peer_failures(ctx, &self.auth.notification_sys().load_service_account(ctx, access_key).await);
        }
    }
}

impl IAMSys {
    // NewServiceAccount - create a new service account
    pub async fn new_service_account(&self, ctx: &Ctx, parent_user: &str, groups: Vec<String>, options: NewServiceAccountOpts) -> Result<(auth::Credentials, Timestamp)> {
        self.initialized_store()?;

        let policy_buf = validate_new_service_account(parent_user, &options)?;
        let mut claims = service_account_policy_claims(parent_user, &options, &policy_buf);
        add_snapshot_claims(&mut claims, &options);
        let (_, replicated) = iam_replication_time(ctx);
        if !replicated {
            let iam_store = self.store();
            let mut claims_map: HashMap<String, serde_json::Value> = claims.into_iter().collect();
            set_iam_parent_revocation_claim(&self.auth, ctx, &*iam_store.iam_storage_api, parent_user, &mut claims_map).await?;
            claims = claims_map.into_iter().collect();
        }

        let mut cred = new_service_account_credentials(parent_user, groups, &options, &mut claims)?;

        if let Some(expiration) = &options.expiration {
            let expiration_in_utc = expiration.with_timezone(&Utc);
            validate_svc_expiration_in_utc(ctx, Timestamp(expiration_in_utc))?;
            cred.expiration = Timestamp(expiration_in_utc);
        }

        let updated_at = self.store().add_service_account(ctx, cred.clone()).await?;

        self.notify_for_service_account(ctx, &cred.access_key).await;
        Ok((cred, updated_at))
    }
}

impl IAMSys {
    // UpdateServiceAccount - edit a service account
    pub async fn update_service_account(&self, ctx: &Ctx, access_key: &str, options: UpdateServiceAccountOpts) -> Result<Timestamp> {
        self.initialized_store()?;

        let updated_at = self.store().update_service_account(ctx, access_key, options).await?;

        self.notify_for_service_account(ctx, access_key).await;
        Ok(updated_at)
    }

    // ListServiceAccounts - lists all service accounts associated to a specific user
    pub async fn list_service_accounts(&self, ctx: &Ctx, access_key: &str) -> Result<Vec<auth::Credentials>> {
        self.initialized_store()?;
        self.await_config_loaded(ctx).await?;
        self.store().list_service_accounts(ctx, access_key).await
    }

    // ListSTSAccounts - lists all STS accounts associated to a specific user
    pub async fn list_sts_accounts(&self, ctx: &Ctx, access_key: &str) -> Result<Vec<auth::Credentials>> {
        self.initialized_store()?;
        self.await_config_loaded(ctx).await?;
        self.store().list_sts_accounts(ctx, access_key).await
    }

    // ListAllAccessKeys - lists all access keys (sts/service accounts)
    pub async fn list_all_access_keys(&self, ctx: &Ctx) -> Result<Vec<auth::Credentials>> {
        self.initialized_store()?;
        self.await_config_loaded(ctx).await?;
        self.store().list_access_keys(ctx).await
    }

    // GetServiceAccount - wrapper method to get information about a service account
    pub async fn get_service_account(&self, ctx: &Ctx, access_key: &str) -> Result<(auth::Credentials, Option<policy::Policy>)> {
        let (mut identity, embedded_policy) = self.get_service_account_identity(ctx, access_key).await?;
        // Hide secret & session keys
        identity.credentials.secret_key = String::new();
        identity.credentials.session_token = String::new();
        Ok((identity.credentials, embedded_policy))
    }

    pub async fn get_service_account_identity(&self, _ctx: &Ctx, access_key: &str) -> Result<(UserIdentity, Option<policy::Policy>)> {
        let (identity, jwt_claims) = self.account_with_claims_of_kind(access_key, auth::Credentials::is_service_account, IamError::NoSuchServiceAccount)?;
        let embedded_policy = embedded_service_account_policy(&jwt_claims)?;
        Ok((identity, embedded_policy))
    }
}
