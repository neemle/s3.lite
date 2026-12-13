use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::UserIdentity;
use s3lite_ports::cmd::iam_cache::IamCache;
use s3lite_time::Timestamp;
use crate::s3_client::pkg::set;
use crate::internal::auth;
use crate::iam_store::deletion_cleanup::ExternalUserPurge;
use crate::iam_store::iam_store_sys::IAMStoreSys;
use crate::iam_store::iam_write_guard::IamWriteGuard;
use crate::iam_store::stored_identity_key::StoredIdentityKey;

impl IAMStoreSys {
    // RevokeTokens - revokes all temporary credentials, or those with matching type,
    // associated with the parent user.
    //
    // The keys it committed and the error of the ones it could not commit come back separately:
    // a revocation that failed for some tokens still committed tombstones for the others, and
    // those have to be published even though the call as a whole failed.
    pub async fn revoke_tokens(&self, ctx: &Ctx, parent_user: &str, token_revoke_type: &str) -> (Vec<String>, Option<Error>) {
        if parent_user.is_empty() {
            return (Vec::new(), Some(anyhow::Error::new(RequestError::InvalidArgument)));
        }
        let before = utc_now();
        let mut cache = self.lock().await;
        let secret = match get_token_signing_key(&self.auth) {
            Ok(secret) => secret,
            Err(error) => return (Vec::new(), Some(error)),
        };
        // Another node may have issued a token whose notification was lost.
        // Enumerate durable identities, retaining cached entries for retrying a
        // partially propagated revocation. Do not hold up cached authentication.
        let accounts = match self.load_durable_sts_accounts(ctx, &mut cache).await {
            Ok(accounts) => accounts,
            Err(error) => return (Vec::new(), Some(error)),
        };
        let mut revoked: Vec<String> = Vec::new();
        let mut failures: Vec<Option<Error>> = Vec::new();
        for (key, identity) in &accounts {
            if identity.credentials.parent_user != parent_user || identity.updated_at.is_after(&before) || identity.credentials.is_expired() {
                continue;
            }
            if !token_revoke_type.is_empty() && !self.has_token_revoke_type(&identity.credentials, &secret, token_revoke_type) {
                continue;
            }
            if let Err(error) = self.delete_user_identity(ctx, &mut cache, key, STS_USER).await {
                failures.push(Some(error));
                continue;
            }
            cache.iam_sts_accounts_map.remove(key);
            revoked.push(key.clone());
        }
        if !revoked.is_empty() {
            cache.updated_at = Timestamp::now();
        }
        (revoked, s3lite_errkit::ErrorSet::join(failures))
    }

    // The cached STS accounts completed with the ones in storage.
    pub(super) async fn load_durable_sts_accounts(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>) -> Result<HashMap<String, UserIdentity>> {
        let mut accounts = cache.iam_sts_accounts_map.clone();
        let accounts_ref = &mut accounts;
        self.with_iam_storage(ctx, cache, |ctx| async move {
            self.load_users(&ctx, STS_USER, accounts_ref).await
        }).await?;
        Ok(accounts)
    }

    // Whether the session token of the credentials carries the given revoke type claim (a token that does not parse does not).
    pub(super) fn has_token_revoke_type(&self, credentials: &auth::Credentials, secret: &str, token_revoke_type: &str) -> bool {
        get_claims_from_token_with_secret_with(&self.auth, &credentials.session_token, secret).is_ok_and(|claims| claims.lookup(TOKEN_REVOKE_TYPE_CLAIM).0 == token_revoke_type)
    }

    // revokeTempUser applies an immutable token's replicated tombstone without
    // touching the parent, its policies, or other (including newer) tokens.
    pub async fn revoke_temp_user(&self, ctx: &Ctx, key: &str, expires_at: Timestamp) -> Result<()> {
        let mut cache = self.lock().await;
        let mut identity = UserIdentity { version: 1, deleted: true, expires_at, ..Default::default() };
        self.save_user_identity(ctx, &mut cache, StoredIdentityKey::new(key, STS_USER), &mut identity).await?;
        cache.iam_sts_accounts_map.remove(key);
        cache.updated_at = Timestamp::now();
        self.forget_in_flight(key);
        Ok(())
    }

    // DeleteUsers - given a set of users or access keys, deletes them along with
    // any derived credentials (STS or service accounts) and any associated policy
    // mappings.
    pub async fn delete_users(&self, ctx: &Ctx, users: Vec<String>) -> Result<()> {
        let targets = Self::deletion_targets(&self.rlock(), &set::create_string_set(users));
        let ctx = &ctx.with_value(ExternalUserPurge);
        let mut failures: Vec<Option<Error>> = Vec::new();
        for (key, user_type) in &targets {
            // External-IDP disablement is an early revocation, not natural token
            // expiration. Preserve the credential's durable ordering boundary.
            if let Err(error) = self.delete_user(ctx, key, *user_type).await
                && !s3lite_errkit::has(&error, &IamRevisionError::RevocationRetained) {
                    failures.push(Some(error));
                }
        }
        s3lite_errkit::ErrorSet::join(failures).map_or(Ok(()), Err)
    }

    // The accounts named by (or derived from a user named by) the set, with their kind.
    pub(super) fn deletion_targets(cache: &IamCache, users_to_delete: &set::StringSet) -> HashMap<String, IAMUserType> {
        [&cache.iam_users_map, &cache.iam_sts_accounts_map]
            .into_iter()
            .flatten()
            .filter(|(key, identity)| users_to_delete.includes(key) || users_to_delete.includes(&identity.credentials.parent_user))
            .map(|(key, identity)| (key.clone(), Self::user_type_of(&identity.credentials)))
            .collect()
    }

    pub(super) fn user_type_of(credentials: &auth::Credentials) -> IAMUserType {
        if credentials.is_service_account() {
            SVC_USER
        } else if credentials.is_temp() {
            STS_USER
        } else {
            REG_USER
        }
    }
}
