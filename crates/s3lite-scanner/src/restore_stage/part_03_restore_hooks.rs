use std::sync::Arc;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_service_core::cmd::ErasureObjects;
use s3lite_service_core::cmd::ErasureServerPools;
use anyhow::Error;
use s3lite_service_core::cmd::ObjRef;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::RESTORE_RESET_ATTEMPT_TIMEOUT;
use crate::RestoreCommit;
use crate::RestoreConvergence::RestoreCommitted;
use crate::RestoreConvergence::RestoreConverged;
use s3lite_types::cmd::RestoreError;
use crate::RestoreLockFn;
use s3lite_ports::cmd::RestoreOwner;
use crate::RestorePlacedFn;
use s3lite_types::cmd::RestoreResetError;
use crate::RestoreConvergence::RestoreStopped;
use anyhow::Result;
use crate::VersionRef;
use s3lite_kernel::domain::kernel::objnames::decode_dir_object;
use s3lite_kernel::domain::kernel::objnames::encode_dir_object;
use s3lite_types::cmd::is_err_object_not_found;
use crate::native_restore_available;
use s3lite_types::cmd::restore_version_id;
use s3lite_ctx::Ctx;

// restoreHooks tie a restore of one set to its caller.
#[derive(Clone)]
pub struct RestoreHooks {
    // lock takes the object lock O of the version, in the lock domain of the
    // object's writes, and returns its release.
    pub lock: RestoreLockFn,
    // placed tells, under O, whether the version still lives in this set.
    pub placed: RestorePlacedFn,
    // clear clears the attempt's ongoing marker after a failure that
    // published nothing, taking O itself, and retries in the background.
    pub clear: Arc<dyn Fn() + Send + Sync>,
}

/// A hook that takes the lock `new_lock` makes, waiting for it as long as `timeout` says, and returns its release.
fn restore_lock_fn(new_lock: impl Fn() -> Arc<dyn RWLocker> + Send + Sync + 'static, timeout: Arc<DynamicTimeout>) -> RestoreLockFn {
    Arc::new(move |ctx: Ctx| {
        let (lock, timeout) = (new_lock(), timeout.clone());
        Box::pin(async move {
            let lock_context = lock.get_lock(&ctx, &timeout).await?;
            let lock_context_to_release = lock_context.clone();
            Ok((lock_context, Box::new(move || lock.unlock_exclusive(lock_context_to_release)) as Box<dyn FnOnce() + Send>))
        })
    })
}

impl ErasureObjects {
    // restoreVersion rehydrates the transitioned version opts address in this
    // set: it stages the copy without the object lock, then commits it under the
    // lock. A failure that published nothing clears the attempt's marker. A
    // publication that reached some drives but not a write quorum converges
    // under the same lock hold, and in bounded background retries after it.
    pub async fn restore_version(&self, ctx: &Ctx, obj: ObjRef<'_>, options: ObjectOptions, hooks: RestoreHooks) -> Result<()> {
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

// restoreAbandon clears the marker of an attempt that published nothing,
// unless another attempt owns the version. A not-found error may come from the
// tier rather than from the version, and the clear checks the marker's owner
// and finds nothing to do for a version that is gone, so it runs then too.
pub fn restore_abandon(error: Error, hooks: &RestoreHooks) -> Result<()> {
    if s3lite_errkit::has(&error, &RestoreError::RestoreSuperseded) {
        return Err(error);
    }
    (hooks.clear)();
    Err(error)
}

impl ErasureServerPools {
    // RestoreTransitionedObject - restore transitioned object content locally on
    // this cluster, see erasureObjects.RestoreTransitionedObject.
    //
    // A POST hands over the restore lock R of the version it registered in
    // opts.Transition.owner; a direct caller takes R here, waiting while ctx
    // lives. The restore runs while R is held, and releases it when it returns.
    pub async fn restore_transitioned_object(&self, ctx: &Ctx, bucket: &str, object: &str, mut options: ObjectOptions) -> Result<()> {
        let pools = self.arc();
        let object = encode_dir_object(object);
        let object = object.as_str();
        let mut owner = options.transition.owner.take();
        if let Some(owner_held) = &owner
            && owner_held.ctx.is_cancelled() {
                // The lock POST handed over ended before the restore ran, such as
                // when its holder lost it while the restore was queued: take it again
                // as a direct caller does. The attempt still has to own the version.
                owner = None;
            }
        // defer func() { owner.release() }()
        let restored = pools.restore_transitioned_object_owned(ctx, ObjRef { bucket, object }, &mut options, &mut owner).await;
        if let Some(owner) = &owner {
            owner.release();
        }
        restored
    }

    /// Clears the attempt's marker after a failure that published nothing; retries in the background when that fails.
    async fn reset_after_failure(&self, obj: ObjRef<'_>, options: &ObjectOptions) {
        let ctx = GLOBAL_CONTEXT.with_timeout(RESTORE_RESET_ATTEMPT_TIMEOUT);
        let reset = self.reset_restore_status_with_context(&ctx, obj.bucket, obj.object, options).await;
        ctx.cancel();
        if reset.is_err() {
            self.recover_restore_status(obj.bucket, obj.object, options.clone());
        }
    }

    /// The hook that clears the attempt's marker on the pools, in the background.
    fn pools_clear_marker(self: &Arc<Self>, obj: ObjRef<'_>, options: &ObjectOptions) -> Arc<dyn Fn() + Send + Sync> {
        let (pools, bucket, object, options) = (self.clone(), obj.bucket.to_string(), obj.object.to_string(), options.clone());
        Arc::new(move || {
            let (pools, bucket, object, options) = (pools.clone(), bucket.clone(), object.clone(), options.clone());
            tokio::spawn(async move { pools.reset_after_failure(ObjRef { bucket: &bucket, object: &object }, &options).await });
        })
    }

    /// The hook that takes the restore lock of the object on the pools.
    fn pool_lock_fn(self: &Arc<Self>, obj: ObjRef<'_>) -> RestoreLockFn {
        let (pools, bucket, object) = (self.clone(), obj.bucket.to_string(), obj.object.to_string());
        restore_lock_fn(move || pools.restore_lock(&bucket, &object), self.deps.operation_timeout.clone())
    }

    /// Tells whether the version still lives in the pool at `index`.
    async fn check_placed(&self, ctx: &Ctx, obj: ObjRef<'_>, options: &ObjectOptions, index: i64) -> Result<()> {
        let (found, error) = self.restore_pool_idx(ctx, obj.bucket, obj.object, options).await;
        if let Some(error) = error {
            return Err(match error.downcast::<RestoreResetError>() {
                Ok(reset) => reset.error,
                Err(error) => error,
            });
        }
        if found != index {
            return Err(anyhow::Error::new(RestoreError::RestoreMoved));
        }
        Ok(())
    }

    /// The hook that tells, under the object lock, whether the version still lives in the pool at `index`.
    fn pool_placed_fn(self: &Arc<Self>, obj: ObjRef<'_>, options: &ObjectOptions, index: i64) -> RestorePlacedFn {
        let (pools, bucket, object, options) = (self.clone(), obj.bucket.to_string(), obj.object.to_string(), options.clone());
        Arc::new(move |ctx: Ctx| {
            let (pools, bucket, object, options) = (pools.clone(), bucket.clone(), object.clone(), options.clone());
            Box::pin(async move { pools.check_placed(&ctx, ObjRef { bucket: &bucket, object: &object }, &options, index).await })
        })
    }

    /// Takes the restore lock of the version `options` address; an empty version ID addresses the version that is latest now.
    async fn take_owner_of_latest(&self, ctx: &Ctx, obj: ObjRef<'_>, options: &mut ObjectOptions, set: &ErasureObjects) -> Result<Arc<RestoreOwner>> {
        let ObjRef { bucket, object } = obj;
        if options.version_id.is_empty() {
            // Restore the version that is latest now, by its own ID.
            let generation = set.read_restore_generation(ctx, VersionRef { bucket, object, version_id: "" }).await?;
            options.version_id = restore_version_id(&generation.fi.version_id);
        }
        self.take_restore_owner(ctx, VersionRef { bucket, object, version_id: &options.version_id }, None).await
    }

    // body of RestoreTransitionedObject after the deferred release is registered
    async fn restore_transitioned_object_owned(self: &Arc<Self>, ctx: &Ctx, obj: ObjRef<'_>, options: &mut ObjectOptions, owner: &mut Option<Arc<RestoreOwner>>) -> Result<()> {
        let ObjRef { bucket, object } = obj;

        // Avoid restoring object from a pool being decommissioned.
        options.skip_decommissioned = true;
        options.no_lock = true;
        let clear_marker = self.pools_clear_marker(obj, options);
        let (index, error) = self.restore_pool_idx(ctx, bucket, object, options).await;
        if let Some(error) = error {
            return match error.downcast::<RestoreResetError>() {
                Ok(reset) => {
                    clear_marker();
                    Err(reset.error)
                }
                Err(error) if is_err_object_not_found(&error) && !options.version_id.is_empty() => {
                    Err(VersionNotFound { bucket: bucket.to_string(), object: decode_dir_object(object), version_id: options.version_id.clone(), ..Default::default() }.into())
                }
                Err(error) => Err(error),
            };
        }
        // A server may have been replaced by an older binary while the restore
        // was queued: such a server knows neither the restore lock nor the
        // staged commit.
        if let Err(error) = native_restore_available(self.deps.ilm, self.deps.notify, ctx).await {
            clear_marker();
            return Err(error);
        }
        let set = self.server_pools[index as usize].get_hashed_set(object);
        if owner.is_none() {
            *owner = Some(self.take_owner_of_latest(ctx, obj, options, &set).await?);
        }
        let hooks = RestoreHooks { lock: self.pool_lock_fn(obj), placed: self.pool_placed_fn(obj, options, index), clear: clear_marker };
        set.restore_version(&owner.as_ref().unwrap().ctx, obj, options.clone(), hooks).await
    }
}
