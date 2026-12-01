use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::{
    UserIdentity,
    get_user_identity_path, new_user_identity,
};
use s3lite_ports::cmd::iam_cache::IamCache;
use crate::pkg::env;
use s3lite_time::Timestamp;
use crate::s3_client::pkg::set;
use crate::admin_types;
use crate::internal::{auth, config};
use crate::iam_store::without_absent::{is_absent, without_secrets};
use crate::iam_store::iam_store_sys::IAMStoreSys;
use crate::iam_store::iam_write_guard::IamWriteGuard;
use crate::iam_store::stored_identity_key::StoredIdentityKey;
use crate::iam_store::access_key_load::AccessKeyLoad;

impl IAMStoreSys {
    // ListServiceAccounts - lists only service accounts from the cache.
    pub async fn list_service_accounts(&self, _ctx: &Ctx, access_key: &str) -> Result<Vec<auth::Credentials>> {
        let cache = self.rlock();

        // Hide secret key & session key here
        Ok(cache.iam_users_map.values()
            .map(|identity| &identity.credentials)
            .filter(|credentials| !access_key.is_empty() && credentials.parent_user == access_key && credentials.is_service_account())
            .map(|credentials| without_secrets(credentials.clone()))
            .collect())
    }

    // ListSTSAccounts - lists only STS accounts from the cache.
    pub async fn list_sts_accounts(&self, _ctx: &Ctx, access_key: &str) -> Result<Vec<auth::Credentials>> {
        let cache = self.rlock();

        // Hide secret key & session key here
        Ok(cache.iam_sts_accounts_map.values()
            .map(|identity| &identity.credentials)
            .filter(|credentials| !access_key.is_empty() && credentials.parent_user == access_key && credentials.is_temp())
            .map(|credentials| without_secrets(credentials.clone()))
            .collect())
    }

    // ListAccessKeys - lists all access keys (sts/service accounts)
    pub async fn list_access_keys(&self, _ctx: &Ctx) -> Result<Vec<auth::Credentials>> {
        let cache = self.rlock();

        let mut access_keys = self.collect_sts_and_service_accounts(&cache);
        for credentials in &mut access_keys {
            credentials.secret_key = String::new();
            if credentials.is_temp() {
                let secret = get_token_signing_key(&self.auth)?;
                // The claims of a temporary account come from its own token; when the token no longer
                // verifies the claims the cache holds are kept. Reading the claims must not skip the
                // clearing of the token below, which is what publishes it.
                match get_claims_from_token_with_secret_with(&self.auth, &credentials.session_token, &secret) {
                    Err(_) => {} // ignore invalid session tokens
                    Ok(claims) => credentials.claims = claims.map_claims.into_iter().collect(),
                }
            }
            credentials.session_token = String::new();
        }

        Ok(access_keys)
    }

    // AddUser - adds/updates long term user account to storage.
    pub async fn add_user(&self, ctx: &Ctx, access_key: &str, update_request: admin_types::AddOrUpdateUserReq) -> Result<Timestamp> {
        let mut cache = self.lock().await;

        cache.updated_at = Timestamp::now();

        // It is not possible to update an STS account or a service account: a user record under their key would replace
        // the cached account and leave the stored one behind.
        if let Some(existing) = cache.iam_users_map.get(access_key)
            && (existing.credentials.is_temp() || existing.credentials.is_service_account()) {
                return Err(anyhow::Error::new(IamError::IAMActionNotAllowed));
            }

        let requested_status = update_request.status.to_string();
        let enabled = requested_status == admin_types::ACCOUNT_ENABLED.to_string() || requested_status == auth::ACCOUNT_ON;
        let mut identity = new_user_identity(auth::Credentials {
            access_key: access_key.to_string(),
            secret_key: update_request.secret_key.clone(),
            status: if enabled { auth::ACCOUNT_ON } else { auth::ACCOUNT_OFF }.to_string(),
            ..Default::default()
        });

        self.save_user_identity(ctx, &mut cache, StoredIdentityKey::new(access_key, REG_USER), &mut identity).await?;
        // (A user of this kind carries no token to read claims from: it is cached as it was stored.)
        cache.iam_users_map.insert(access_key.to_string(), identity.clone());
        cache.updated_at = Timestamp::now();

        Ok(identity.updated_at.clone())
    }

    // GetSTSAndServiceAccounts - returns all STS and Service account credentials.
    pub fn get_sts_and_service_accounts(&self) -> Vec<auth::Credentials> {
        let cache = self.rlock();

        self.collect_sts_and_service_accounts(&cache)
    }

    pub fn collect_sts_and_service_accounts(&self, cache: &IamCache) -> Vec<auth::Credentials> {
        let service_accounts = cache.iam_users_map.values().map(|identity| &identity.credentials).filter(|credentials| credentials.is_service_account());
        let sts_accounts = cache.iam_sts_accounts_map.values().map(|identity| &identity.credentials);
        service_accounts.chain(sts_accounts).cloned().collect()
    }

    // RefreshUserGroups sets the groups of the STS or service-account
    // credential that credentials was read from to groups, on the record stored now
    // (see editStoredIdentity). Nothing else of the record changes. A
    // credential that is gone, expired or now has another parent, whose groups
    // the directory lookup did not compute, is left alone in storage and
    // dropped from the cache. It reports whether it wrote.
    pub async fn refresh_user_groups(&self, ctx: &Ctx, credentials: auth::Credentials, groups: Vec<String>) -> Result<bool> {
        let mut cache = self.lock().await;

        let mut user_type = SVC_USER;
        if !credentials.is_service_account() {
            if !credentials.is_temp() {
                return Err(anyhow::Error::new(RequestError::InvalidArgument));
            }
            user_type = STS_USER;
        }
        let parent_user = credentials.parent_user.clone();
        let edited = self.edit_stored_identity(ctx, &mut cache, StoredIdentityKey::new(&credentials.access_key, user_type), Box::new(move |stored: &mut UserIdentity| -> Result<()> {
            if stored.credentials.parent_user != parent_user || stored.credentials.is_expired() {
                return Err(anyhow::Error::new(IamRevisionError::IdentityGone));
            }
            if set::create_string_set(stored.credentials.groups.clone()).equals(set::create_string_set(groups.clone())) {
                return Err(anyhow::Error::new(IamRevisionError::IdentityUnchanged));
            }
            stored.credentials.groups = groups.clone();
            Ok(())
        })).await;
        match edited {
            Err(error) if s3lite_errkit::has(&error, &IamRevisionError::IdentityGone) || s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate) => Ok(false),
            Err(error) => Err(error),
            Ok((_, unchanged)) => Ok(!unchanged),
        }
    }

    // editStoredIdentity applies edit to identity accessKey of userType as it
    // is stored now, under its revision lock (see iamIdentityEdit), and caches
    // the result. The caller holds the cache lock. When the identity is absent
    // or deleted in storage, or edit returns IamRevisionError::IdentityGone because it is
    // no longer the identity the edit addressed, IamRevisionError::IdentityGone is
    // returned; a replicated edit older than what is stored returns
    // IamRevisionError::StaleUpdate. Either way storage holds something else than the
    // cached copy, which is dropped, so a lookup loads what is stored.
    pub async fn edit_stored_identity(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, key: StoredIdentityKey<'_>, edit: Box<dyn Fn(&mut UserIdentity) -> Result<()> + Send + Sync>) -> Result<(UserIdentity, bool)> {
        let StoredIdentityKey { access_key, user_type } = key;
        let mut operation = IamIdentityEdit { user_identity: UserIdentity::default(), access_key: access_key.to_string(), edit, unchanged: false };
        let saved = self.save_iam_revision(ctx, cache, IamRevisionTarget { path: &get_user_identity_path(access_key, user_type), opts: vec![] }, &mut operation).await;
        if let Err(error) = &saved
            && (s3lite_errkit::has(error, &IamRevisionError::IdentityGone) || s3lite_errkit::has(error, &IamRevisionError::StaleUpdate)) {
                // Storage holds something else than the cached copy: drop it.
                self.forget_cached_identity(cache, access_key, user_type);
            }
        saved?;
        if let Err(error) = cache.update_user_with_claims(access_key, operation.user_identity.clone(), &|saved_identity| extract_jwt_claims(&self.auth, saved_identity)) {
            // Stored but not cached: a lookup loads it.
            self.forget_cached_identity(cache, access_key, user_type);
            return Err(error);
        }
        Ok((operation.user_identity.clone(), operation.unchanged))
    }

    // forgetCachedIdentity drops identity accessKey of userType from the cache;
    // a lookup then loads it from storage. Users and service accounts share a
    // map, so an entry of the other kind under the same key is kept.
    pub fn forget_cached_identity(&self, cache: &mut IamCache, access_key: &str, user_type: IAMUserType) {
        match user_type {
            STS_USER => {
                cache.iam_sts_accounts_map.remove(access_key);
            }
            _ => {
                if let Some(identity) = cache.iam_users_map.get(access_key)
                    && identity.credentials.is_service_account() == (user_type == SVC_USER) {
                        cache.iam_users_map.remove(access_key);
                    }
            }
        }
        cache.updated_at = Timestamp::now();
        self.forget_in_flight(access_key);
    }
}

impl IAMStoreSys {
    // LoadUser - attempts to load user info from storage and updates cache.
    pub async fn load_user_by_access_key(&self, ctx: &Ctx, access_key: &str) -> Result<()> {
        let group_load = env::get_value("_S3LITE_IAM_GROUP_REFRESH", config::ENABLE_OFF) == config::ENABLE_ON;
        let loader = AccessKeyLoad { store: self, access_key, group_load };

        let loaded = match &self.group {
            Some(singleflight) => {
                let (result, _) = singleflight.work(access_key, || async { loader.load(ctx).await.map_err(s3lite_errkit::Shared::new) }).await;
                result.map_err(|shared| shared.error())
            }
            None => loader.load(ctx).await,
        };
        match loaded {
            Err(error) if is_absent(&error) => Ok(()),
            other => other,
        }
    }
}

#[cfg(test)]
#[path = "stored_identity_edit_tests.rs"]
mod stored_identity_edit_tests;

