// The original server holds every derived credential in memory, so removing a user removes all of them there. This server
// loads tokens on use, and what another server wrote may not be loaded at all: on a store both read, the children of a
// removed user are therefore looked for where they are stored.
use crate::iam_etcd_store::IAMEtcdStore;
use crate::iam_store::deletion_cleanup::DeletionCleanup;
use crate::iam_store::identity_table::IdentityTable;
use crate::internal::auth;
use crate::{
    ConfigError, IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX, IAM_CONFIG_STS_PREFIX, IAMObjectStore, IAMStoreSys, IAMUserType, IamWriteGuard,
    STS_USER, SVC_USER, StoredIdentityKey, UserIdentity, extract_jwt_claims, get_user_identity_path, iam_child_deletion_context,
    iam_credential_survives_revocation,
};
use anyhow::Result;
use s3lite_ctx::Ctx;

impl IAMStoreSys {
    pub(super) async fn delete_stored_derived_credentials(&self, cache: &mut IamWriteGuard<'_>, cleanup: &mut DeletionCleanup<'_>) {
        if !self.removals_are_real() {
            return;
        }
        for (user_type, prefix) in [(SVC_USER, IAM_CONFIG_SERVICE_ACCOUNTS_PREFIX), (STS_USER, IAM_CONFIG_STS_PREFIX)] {
            // one unreadable record may be anybody's child: it is reported, and the others are still removed
            for name in self.names_to_clean(prefix, cleanup).await {
                let deleted = self.delete_stored_child(cache, StoredIdentityKey::new(&name, user_type), cleanup).await;
                cleanup.record(deleted);
            }
        }
    }

    // The stored names below `prefix`; a failed listing is one of the failures of the clean-up.
    pub(super) async fn names_to_clean(&self, prefix: &str, cleanup: &mut DeletionCleanup<'_>) -> Vec<String> {
        let listed = self.stored_identity_names(&cleanup.ctx, prefix).await;
        listed.unwrap_or_else(|error| {
            cleanup.record(Err(error));
            Vec::new()
        })
    }

    // Deletes the stored identity when it derives from the removed user and was not issued after the removal.
    async fn delete_stored_child(&self, cache: &mut IamWriteGuard<'_>, key: StoredIdentityKey<'_>, cleanup: &DeletionCleanup<'_>) -> Result<()> {
        let StoredIdentityKey { access_key: name, user_type } = key;
        let (child, claims_known) = self.stored_child(&cleanup.ctx, name, user_type).await?;
        if child.credentials.parent_user != cleanup.access_key || iam_credential_survives_revocation(&child.credentials, cleanup.boundary.clone()) {
            return Ok(());
        }
        // Without claims only the record tells whose the credential is, not whether it was issued after the removal. A
        // removal asked for here is later than everything stored; any other one keeps the credential and reports it.
        if !cleanup.asked_here {
            claims_known?;
        }
        self.remove_stored_child(&cleanup.ctx, cache, StoredIdentityKey::new(name, user_type), &child).await
    }

    async fn remove_stored_child(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, key: StoredIdentityKey<'_>, child: &UserIdentity) -> Result<()> {
        let StoredIdentityKey { access_key: name, user_type } = key;
        let table = if user_type == STS_USER { IdentityTable::StsAccounts } else { IdentityTable::UsersAndServiceAccounts };
        table.of(cache).remove(name);
        self.forget_in_flight(name);
        let (child_ctx, _) = iam_child_deletion_context(ctx.clone(), child);
        self.delete_user_identity(&child_ctx, cache, name, user_type).await
    }

    // The names of the identities stored below `prefix`, the removed ones included.
    pub(super) async fn stored_identity_names(&self, ctx: &Ctx, prefix: &str) -> Result<Vec<String>> {
        let store = self.iam_storage_api.as_any();
        if let Some(etcd_store) = store.downcast_ref::<IAMEtcdStore>() {
            return etcd_store.identity_names(ctx, prefix).await;
        }
        store.downcast_ref::<IAMObjectStore>().expect("IAM is stored in etcd or in the object layer").identity_names(ctx, prefix).await
    }

    // The stored record of a child with the claims of its token, and whether the claims are known; the default (no parent)
    // when it is gone meanwhile.
    async fn stored_child(&self, ctx: &Ctx, name: &str, user_type: IAMUserType) -> Result<(UserIdentity, Result<()>)> {
        let mut child = UserIdentity::default();
        match self.iam_storage_api.load_iam_config(ctx, &mut child, &get_user_identity_path(name, user_type)).await {
            Err(error) if !s3lite_errkit::has(&error, &ConfigError::NotFound) => return Err(error),
            _ => {}
        }
        let mut claims_known = Ok(());
        if !child.credentials.session_token.is_empty() {
            match extract_jwt_claims(&self.auth, &child) {
                Ok(claims) => child.credentials.claims = claims.map().into_iter().collect(),
                // claims stored beside the token are those of the token
                Err(error) if child.credentials.claims.is_empty() && may_be_read_later(&child.credentials) => {
                    claims_known = Err(error.context(format!("the claims of `{name}` cannot be read")));
                }
                Err(_) => {}
            }
        }
        Ok((child, claims_known))
    }
}

// Whether the token of the credential may still tell its claims: a signed token that has not expired, which a key that
// is not at hand now may read. Anything else never will.
fn may_be_read_later(credentials: &auth::Credentials) -> bool {
    let parts: Vec<&str> = credentials.session_token.split('.').collect();
    parts.len() == 3 && parts.iter().all(|part| !part.is_empty()) && !credentials.is_expired()
}
