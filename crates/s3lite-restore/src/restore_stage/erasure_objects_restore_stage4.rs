use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::cmd::RestoreConvergence::{RestoreCommitted, RestoreConverged, RestoreStopped};
use crate::restore_stage::restore_owner::restore_abandon;
use crate::restore_stage::restore_commit::RestoreCommit;
use crate::restore_stage::restore_hooks::RestoreHooks;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsRestoreStage4 {
    // restoreVersion rehydrates the transitioned version opts address in this
    // set: it stages the copy without the object lock, then commits it under the
    // lock. A failure that published nothing clears the attempt's marker. A
    // publication that reached some drives but not a write quorum converges
    // under the same lock hold, and in bounded background retries after it.
    async fn restore_version(&self, ctx: &Ctx, obj: ObjRef<'_>, options: ObjectOptions, hooks: RestoreHooks) -> Result<()>;
    /// Commits the staged copy under the object lock, and converges what a failed commit left on some drives.
    async fn publish_staged(&self, ctx: &Ctx, commit: &RestoreCommit<'_>, hooks: &RestoreHooks) -> Result<()>;
}

impl ErasureObjectsRestoreStage4 for ErasureObjects {
    // restoreVersion rehydrates the transitioned version opts address in this
    // set: it stages the copy without the object lock, then commits it under the
    // lock. A failure that published nothing clears the attempt's marker. A
    // publication that reached some drives but not a write quorum converges
    // under the same lock hold, and in bounded background retries after it.
    async fn restore_version(&self, ctx: &Ctx, obj: ObjRef<'_>, options: ObjectOptions, hooks: RestoreHooks) -> Result<()> {
        let state = match self.stage_restore(ctx, obj.bucket, obj.object, &options).await {
            Err(error) => return restore_abandon(error, &hooks),
            Ok(state) => state,
        };
        // defer er.deleteAll(context.Background(), sysMetaTmpBucket, st.tmpID)
        let commit = RestoreCommit { obj, state: &state, options: &options, placed: &hooks.placed };
        let published = self.publish_staged(ctx, &commit, &hooks).await;
        self.delete_all(self.sys().tmp(), &state.tmp_id).await;
        published
    }

    /// Commits the staged copy under the object lock, and converges what a failed commit left on some drives.
    async fn publish_staged(&self, ctx: &Ctx, commit: &RestoreCommit<'_>, hooks: &RestoreHooks) -> Result<()> {
        let (lock_context, unlock) = match (hooks.lock)(ctx.clone()).await {
            Err(error) => return restore_abandon(error, hooks),
            Ok(locked) => locked,
        };
        let (publication, error) = self.commit_restore(&lock_context.context(), commit).await;
        let Some(error) = error else {
            unlock();
            return Ok(());
        };
        let Some(publication) = publication else {
            unlock();
            return restore_abandon(error, hooks);
        };
        let (outcome, converge_error) = self.converge_restore(&lock_context.context(), &publication).await;
        unlock();
        match outcome {
            RestoreCommitted => Ok(()),
            RestoreConverged => Err(error),
            RestoreStopped => {
                self.log_restore_not_converged(&publication, converge_error.as_ref());
                Err(error)
            }
            _ => {
                self.recover_restore_publication(publication, hooks.lock.clone());
                Err(error)
            }
        }
    }
}
