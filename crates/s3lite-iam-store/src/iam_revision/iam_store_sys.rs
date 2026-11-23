use crate::*;
use crate::prelude::*;
use std::any::Any;
use crate::internal::auth;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::iam_cache::iam_replication_time;
use crate::iam_revision::iam_deletion::{check_iam_parent_revision, load_iam_revision, save_iam_revision};
use crate::iam_revision::iam_revision_target::IamRevisionTarget;
use crate::iam_revision::iam_revision_error::IamRevisionError;

impl IAMStoreSys {
    pub async fn check_iam_revision(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, path: &str, deleting: bool) -> Result<()> {
        let (at, replicated) = iam_replication_time(ctx);
        if !replicated {
            return Ok(());
        }
        self.with_iam_storage(ctx, cache, |ctx| async move {
            let revision = load_iam_revision(&ctx, self.iam_storage_api.as_ref(), path).await?;
            if revision.timestamp().is_after(&at) || (revision.deleted && !deleting && !at.is_after(&revision.timestamp())) {
                return Err(anyhow::Error::new(IamRevisionError::StaleUpdate));
            }
            Ok(())
        }).await
    }
}

impl IAMStoreSys {
    // Called with the IAM writer mutex and cache lock held (`cache` is the guard holding them). Persistence only
    // touches the caller's record, not the cache. Keep writers serialized while
    // allowing cached authentication reads throughout storage and lock waits: the cache lock is released
    // for the storage call (`cache` is borrowed mutably, so the caller cannot touch the cache meanwhile)
    // and taken back afterwards.
    pub async fn with_iam_storage<F, Fut>(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, fn_: F) -> Result<()>
    where
        F: FnOnce(Ctx) -> Fut,
        Fut: std::future::Future<Output = Result<()>>,
    {
        cache.unlock_cache();
        let ctx = ctx.with_timeout(DEFAULT_CONTEXT_TIMEOUT);
        let res = fn_(ctx.clone()).await;
        ctx.cancel();
        cache.relock_cache();
        res
    }

    pub async fn save_iam_revision(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, target: IamRevisionTarget<'_>, item: &mut (dyn Any + Send + Sync)) -> Result<()> {
        self.with_iam_storage(ctx, cache, |ctx| async move {
            save_iam_revision(&self.auth, &ctx, self.iam_storage_api.as_ref(), target, item).await
        }).await
    }

    pub async fn check_iam_parent_revision(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, credentials: &auth::Credentials) -> Result<()> {
        self.with_iam_storage(ctx, cache, |ctx| async move {
            check_iam_parent_revision(&self.auth, &ctx, self.iam_storage_api.as_ref(), credentials).await
        }).await
    }
}

impl IAMStoreSys {
    pub async fn save_policy_doc(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, policy_name: &str, policy_doc: &mut PolicyDoc) -> Result<()> {
        self.save_iam_revision(ctx, cache, IamRevisionTarget { path: &get_policy_doc_path(policy_name), opts: vec![] }, policy_doc).await
    }

    pub async fn save_mapped_policy(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, key: MappedPolicyKey<'_>, mapped_policy: &mut MappedPolicy) -> Result<()> {
        let path = get_mapped_policy_path(key.name, key.user_type, key.is_group);
        self.save_iam_revision(ctx, cache, IamRevisionTarget { path: &path, opts: vec![] }, mapped_policy).await
    }

    pub async fn save_user_identity(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, user: StoredIdentityKey<'_>, identity: &mut UserIdentity) -> Result<()> {
        let target = IamRevisionTarget { path: &get_user_identity_path(user.access_key, user.user_type), opts: vec![] };
        self.save_iam_revision(ctx, cache, target, identity).await
    }

    pub async fn save_group_info(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, name: &str, group_info: &mut GroupInfo) -> Result<()> {
        self.save_iam_revision(ctx, cache, IamRevisionTarget { path: &get_group_info_path(name), opts: vec![] }, group_info).await
    }

    pub async fn delete_policy_doc(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, name: &str) -> Result<()> {
        let target = IamRevisionTarget { path: &get_policy_doc_path(name), opts: vec![] };
        self.save_iam_revision(ctx, cache, target, &mut PolicyDoc { version: 1, deleted: true, ..Default::default() }).await
    }

    pub async fn delete_mapped_policy(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, key: MappedPolicyKey<'_>) -> Result<()> {
        let path = get_mapped_policy_path(key.name, key.user_type, key.is_group);
        let mut deleted = MappedPolicy { version: 1, deleted: true, ..Default::default() };
        self.save_iam_revision(ctx, cache, IamRevisionTarget { path: &path, opts: vec![] }, &mut deleted).await
    }

    pub async fn delete_user_identity(&self, ctx: &Ctx, cache: &mut IamWriteGuard<'_>, name: &str, user_type: IAMUserType) -> Result<()> {
        let target = IamRevisionTarget { path: &get_user_identity_path(name, user_type), opts: vec![] };
        self.save_iam_revision(ctx, cache, target, &mut UserIdentity { version: 1, deleted: true, ..Default::default() }).await
    }
}
