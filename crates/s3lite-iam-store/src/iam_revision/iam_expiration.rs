use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use crate::iam_revision::iam_expire_identity::IamExpireIdentity;
use crate::iam_revision::iam_deletion::{iam_deletion_path, save_iam_revision, trim_iam_key};
use crate::iam_revision::iam_revision_target::IamRevisionTarget;
use crate::iam_revision::iam_expiration_cleanup_state::IamExpirationCleanupState;

pub fn iam_replication_marker(item: &IamReplicationItem) -> (String, String) {
    let mut path = iam_deletion_path(&item.sriam_item);
    if let Some(boundary) = &item.user_revocation {
        path = get_user_identity_path(&boundary.user, REG_USER);
    }
    if let Some(boundary) = &item.group_revocation {
        path = get_group_info_path(&boundary.group);
    }
    (path, item.type_.clone() + ":" + &item.updated_at.to_rfc3339_nano())
}

// Called under the identity's distributed revision lock, after verifying that
// its immutable STS token (or early-revocation retention) has expired. Only the
// old token-key mapping is removed; the reusable parent mapping is unaffected.
pub async fn expire_iamsts_config(ctx: &Ctx, store: &dyn IAMStorageAPI, path: &str) -> Result<()> {
    let key = trim_iam_key(path, IAM_CONFIG_STS_PREFIX, &format!("/{IAM_IDENTITY_FILE}"));
    if let Err(error) = store.delete_iam_config(ctx, &get_mapped_policy_path(key, STS_USER, false)).await
        && !s3lite_errkit::has(&error, &ConfigError::NotFound) {
            return Err(error);
        }
    store.delete_iam_config(ctx, path).await
}

pub fn with_iam_expiration_cleanup(ctx: &Ctx) -> Ctx {
    if ctx.value::<Arc<IamExpirationCleanupState>>().is_some() {
        return ctx.clone();
    }
    ctx.with_value(Arc::new(IamExpirationCleanupState::default()))
}

pub async fn best_effort_iam_expiration(auth: &AuthCtx<'_>, ctx: &Ctx, store: &dyn IAMStorageAPI, path: &str) {
    let state = ctx.value::<Arc<IamExpirationCleanupState>>();
    if ctx.err().is_some() || (state.is_some() && state.as_ref().unwrap().failed.load(Ordering::SeqCst)) {
        return;
    }
    let ctx = ctx.with_timeout(std::time::Duration::from_secs(1));
    let _cancel = scopeguard::guard((), |_| ctx.cancel());
    // Failure leaves the expired record and its existing version intact.
    // Stop optional reclamation for this load, while still loading healthy
    // users. Healthy cleanup has no per-scan quota that could build a backlog.
    if let Err(error) = save_iam_revision(auth, &ctx, store, IamRevisionTarget { path, opts: vec![] }, &mut IamExpireIdentity {}).await {
        if let Some(state) = &state {
            state.failed.store(true, Ordering::SeqCst);
        }
        iam_log_if(&ctx, error, &[]);
    }
}
