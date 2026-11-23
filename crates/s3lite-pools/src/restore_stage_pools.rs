use anyhow::{Result, anyhow};
use crate::erasure_server_pool::ErasureServerPools;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::objnames::{decode_dir_object, encode_dir_object};
use s3lite_objects::erasure::ErasureObjects;
use s3lite_objects::restore_generation::VersionRef;
use s3lite_ports::cmd::engine_vocab::RestoreOwner;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_restore::restore_stage::{
    ErasureObjectsRestoreStage4, RestoreHooks, RestoreLockFn, RestorePlacedFn, restore_lock_fn,
    restore_owner_resource,
};
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{ObjRef, native_restore_available, pools};
use s3lite_types::cmd::{OperationTimedOut, is_err_object_not_found};
use s3lite_types::cmd::restore_attempt::{
    RESTORE_RESET_ATTEMPT_TIMEOUT, RestoreError, RestoreResetError, restore_version_id,
};
use std::sync::Arc;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_ctx::Ctx;

impl ErasureServerPools {
    // takeRestoreOwner takes the restore lock of a version. With a nil timeout it
    // waits for as long as ctx lives, as a direct caller does; otherwise it gives
    // up after timeout. ctx must outlive the restore that the lock is held for.
    pub async fn take_restore_owner(&self, ctx: &Ctx, version: VersionRef<'_>, timeout: Option<Arc<DynamicTimeout>>) -> Result<Arc<RestoreOwner>> {
        loop {
            // A new instance for each try: a distributed unlock retries in the
            // background and could release a later try of the same instance.
            let lock = self.new_ns_lock(self.sys().meta(), [&restore_owner_resource(version.bucket, version.object, version.version_id)]);
            let wait = timeout.clone().unwrap_or_else(|| self.deps.ilm.restore_lock_timeout.read().clone());
            let lock_context = match lock.get_lock(ctx, &wait).await {
                Ok(lock_context) => lock_context,
                Err(error) if timeout.is_none() && s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some() => continue,
                Err(error) => return Err(error),
            };
            let owner_ctx = lock_context.context().child(); let cancel = owner_ctx.clone();
            return Ok(Arc::new(RestoreOwner::new(lock, lock_context, owner_ctx, cancel)));
        }
    }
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
