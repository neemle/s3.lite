use std::sync::Arc;
use s3lite_service_core::cmd::ErasureServerPools;
use s3lite_service_core::cmd::Error;
use std::collections::HashMap;
use s3lite_service_core::cmd::ObjRef;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::OperationTimedOut;
use s3lite_types::cmd::RESTORE_ATTEMPT_KEY;
use s3lite_types::cmd::RESTORE_TAKEOVER_WAIT;
use s3lite_types::cmd::RestoreAttempt;
use s3lite_types::cmd::RestoreError;
use s3lite_ports::cmd::RestoreOwner;
use s3lite_ports::cmd::RestoreRequestStatus;
use s3lite_types::cmd::RestoreResetError;
use s3lite_service_core::cmd::Result;
use s3lite_ports::cmd::TransitionOptions;
use crate::VersionRef;
use anyhow::anyhow;
use s3lite_types::reloc::ilm::completed_restore_obj;
use s3lite_kernel::domain::kernel::objnames::decode_dir_object;
use s3lite_kernel::domain::kernel::objnames::encode_dir_object;
use s3lite_types::cmd::is_err_object_not_found;
use s3lite_types::cmd::is_err_version_not_found;
use s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout;
use s3lite_types::cmd::new_restore_attempt;
use s3lite_types::reloc::ilm::ongoing_restore_obj;
use s3lite_types::cmd::restore_version_id;
use crate::sleep_unless_cancelled;
use s3lite_service_core::cmd::storage_log_if;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use crate::version_is_absent;
use crate::version_is_gone;
use s3lite_ctx::Ctx;
use crate::internal::http as xhttp;

/// A POST restore on its way to the pools: the object, what POST asked for, the version it resolved and the restore lock
/// R it holds for the restore.
struct PostedRestore<'a> {
    bucket: &'a str,
    object: &'a str,
    options: ObjectOptions,
    target: &'a ObjectInfo,
    version_id: &'a str,
    owner: Arc<RestoreOwner>,
}

impl PostedRestore<'_> {
    fn version(&self) -> VersionRef<'_> {
        VersionRef { bucket: self.bucket, object: self.object, version_id: self.version_id }
    }

    /// Updates the restore fields of the version on the pool, the way POST asks. It returns the new attempt, when this POST
    /// started one.
    async fn register(&self, pools: &ErasureServerPools, ctx: &Ctx, pool_index: usize, date: &str) -> (ObjectInfo, Option<Error>, Option<RestoreAttempt>) {
        let expected = new_restore_attempt(self.target);
        let request = self.options.transition.restore_request.clone().unwrap();
        let request_days = request.days.to_string(); // the closure below must be Send (RestoreObjectRequest holds non-Sync select state)
        let (bucket, object, restore_expiry) = (self.bucket, self.object, self.options.transition.restore_expiry);
        let mut attempt: Option<RestoreAttempt> = None;
        let set = pools.server_pools[pool_index].get_hashed_set(self.object);
        let (object_info, error) = set.update_restore_status(ctx, self.version(), &mut |object_info: &ObjectInfo, metadata: &mut HashMap<String, String>, _: &HashMap<String, bool>| -> Result<()> {
            if !expected.targets(object_info) {
                // Not the version POST resolved, or no longer transitioned.
                return Err(InvalidObjectState { bucket: bucket.to_string(), object: decode_dir_object(object), ..Default::default() }.into());
            }
            attempt = None;
            metadata.insert(xhttp::AMZ_RESTORE_EXPIRY_DAYS.to_string(), request_days.clone());
            metadata.insert(xhttp::AMZ_RESTORE_REQUEST_DATE.to_string(), date.to_string());
            if !object_info.restore_ongoing && !msgp::time_is_go_zero(&object_info.restore_expires) {
                // Cleanup removes a restored copy together with its header.
                metadata.insert(xhttp::AMZ_RESTORE.to_string(), completed_restore_obj(restore_expiry).string());
                metadata.remove(RESTORE_ATTEMPT_KEY);
                return Ok(());
            }
            let new_attempt = new_restore_attempt(object_info);
            metadata.insert(xhttp::AMZ_RESTORE.to_string(), ongoing_restore_obj().string());
            metadata.insert(RESTORE_ATTEMPT_KEY.to_string(), new_attempt.id.clone());
            attempt = Some(new_attempt);
            Ok(())
        }).await;
        (object_info, error, attempt)
    }
}

impl ErasureServerPools {
    // restoreRequest records a POST restore on target, the version that POST
    // resolved, on a fresh read under the object lock. The version must still
    // be target: a replacement under the same version ID is refused. A copy that
    // still holds its restored data is renewed. Otherwise the version is marked
    // ongoing for a new attempt, which also takes over a marker that no running
    // restore holds. Only the copy that is to be restored is written, so no copy
    // claims a restored copy it does not hold.
    //
    // It takes the restore lock R of the version before the object lock O. A
    // running restore holds R for its whole run, so a POST that cannot take R
    // within the takeover wait answers from the drives: in progress when they
    // show the version ongoing, and a retryable timeout otherwise, such as while
    // another POST of the version registers. ctx must outlive the request: a new
    // attempt keeps R in the returned status.
    pub async fn restore_request(&self, ctx: &Ctx, obj: ObjRef<'_>, options: ObjectOptions, target: &ObjectInfo) -> Result<RestoreRequestStatus> {
        let object = encode_dir_object(obj.object);
        let version_id = restore_version_id(&target.version_id);
        let version = VersionRef { bucket: obj.bucket, object: &object, version_id: &version_id };
        let owner = match self.take_restore_owner(ctx, version, Some(new_dynamic_timeout(RESTORE_TAKEOVER_WAIT, RESTORE_TAKEOVER_WAIT))).await {
            Ok(owner) => owner,
            Err(error) => {
                if s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some() && self.restore_running(ctx, version).await? {
                    return Err(anyhow::Error::new(RestoreError::RestoreInProgress));
                }
                return Err(error);
            }
        };
        // defer func() { if status.attempt == nil { owner.release() } }()
        let posted = PostedRestore { bucket: obj.bucket, object: &object, options, target, version_id: &version_id, owner: owner.clone() };
        let status = self.restore_request_locked(&posted).await;
        match &status {
            Ok(status) if status.attempt.is_some() => {}
            _ => owner.release(),
        }
        status
    }

    // body of restoreRequest after the restore lock R is taken
    async fn restore_request_locked(&self, posted: &PostedRestore<'_>) -> Result<RestoreRequestStatus> {
        let lock = self.restore_lock(posted.bucket, posted.object);
        let lock_context = lock.get_lock(&posted.owner.ctx, &self.deps.operation_timeout).await?;
        let ctx = lock_context.context();
        // defer lk.Unlock(lkctx)
        let status = self.register_posted_restore(&ctx, posted).await;
        lock.unlock_exclusive(lock_context);
        status
    }

    async fn register_posted_restore(&self, ctx: &Ctx, posted: &PostedRestore<'_>) -> Result<RestoreRequestStatus> {
        let (bucket, object, options) = (posted.bucket, posted.object, &posted.options);
        let copies = self.object_pool_infos(ctx, bucket, object, ObjectOptions {
            version_id: posted.version_id.to_string(),
            versioned: options.versioned,
            version_suspended: options.version_suspended,
            transition: options.transition.clone(),
            ..Default::default()
        }).await?;
        // Restore the copy reads serve first, outside pools being decommissioned,
        // as RestoreTransitionedObject does.
        let Some(copy) = copies.iter().find(|copy| !self.is_suspended(copy.index)) else {
            return Err(VersionNotFound { bucket: bucket.to_string(), object: decode_dir_object(object), version_id: posted.version_id.to_string(), ..Default::default() }.into());
        };
        let date = utc_now().format("%a, %d %b %Y %H:%M:%S GMT").to_string();
        let (object_info, error, attempt) = posted.register(self, ctx, copy.index, &date).await;
        if let Some(error) = error {
            if let Some(attempt) = &attempt {
                // The marker may have reached some drives, or all of them.
                self.recover_restore_status(bucket, object, ObjectOptions {
                    version_id: attempt.version_id.clone(),
                    transition: TransitionOptions { attempt: Some(Arc::new(attempt.clone())), ..Default::default() },
                    ..Default::default()
                });
            }
            return Err(error);
        }
        Ok(match attempt {
            None => RestoreRequestStatus { obj_info: object_info, ..Default::default() },
            Some(attempt) => RestoreRequestStatus { obj_info: object_info, attempt: Some(attempt), owner: Some(posted.owner.clone()), date },
        })
    }

    // restoreRunning reports, without the object lock and within the takeover
    // wait, whether the drives show a restore of the version ongoing in a pool.
    // An error means that this cannot be told.
    pub async fn restore_running(&self, ctx: &Ctx, version: VersionRef<'_>) -> Result<bool> {
        let ctx = ctx.with_timeout(RESTORE_TAKEOVER_WAIT);
        let running = self.restore_running_in_pools(&ctx, version).await;
        ctx.cancel();
        running
    }

    async fn restore_running_in_pools(&self, ctx: &Ctx, version: VersionRef<'_>) -> Result<bool> {
        for pool in self.server_pools.iter() {
            let generation = match pool.get_hashed_set(version.object).read_restore_generation(ctx, version).await {
                Err(error) if version_is_absent(&error) => continue,
                Err(error) => return Err(version.object_err(error)),
                Ok(generation) => generation,
            };
            // A generation whose drives disagree has no restore fields in fi: its markers are the ongoing ones.
            if !generation.ongoing.is_empty() || generation.fi.to_object_info(self.deps.cfg, version.bucket, version.object, false).restore_ongoing {
                return Ok(true);
            }
        }
        Ok(false)
    }

    // restorePoolIdx returns the pool whose copy the restore rehydrates: the one
    // POST marked for its attempt, or for a direct caller the existing version.
    pub async fn restore_pool_idx(&self, ctx: &Ctx, bucket: &str, object: &str, options: &ObjectOptions) -> (i64, Option<Error>) {
        let Some(attempt) = options.transition.attempt.clone() else {
            // Restore an existing version, not the latest version's write location.
            let mut lookup_opts = options.clone();
            lookup_opts.metadata_chg = true;
            return match self.get_pool_idx_existing_with_opts(ctx, bucket, object, lookup_opts).await {
                Err(error) if is_err_object_not_found(&error) | is_err_version_not_found(&error) => (-1, Some(error)),
                Err(error) => (-1, Some(RestoreResetError { error }.into())),
                Ok(index) => (index as i64, None),
            };
        };
        let version = VersionRef { bucket, object, version_id: &attempt.version_id };
        let mut found = false;
        for (index, pool) in self.server_pools.iter().enumerate() {
            let generation = match pool.get_hashed_set(object).read_restore_generation(ctx, version).await {
                Err(error) if version_is_absent(&error) => continue,
                Err(error) => return (-1, Some(RestoreResetError { error: version.object_err(error) }.into())),
                Ok(generation) => generation,
            };
            found = true;
            if !self.is_suspended(index) && attempt.owns_generation(&generation, bucket, object) {
                return (index as i64, None);
            }
        }
        if !found {
            return (-1, Some(VersionNotFound { bucket: bucket.to_string(), object: decode_dir_object(object), version_id: attempt.version_id.clone(), ..Default::default() }.into()));
        }
        (-1, Some(anyhow::Error::new(RestoreError::RestoreSuperseded)))
    }

    // recoverRestoreStatus retries, in memory and for a bounded time, to clear the
    // ongoing marker that a failed restore left behind, so a later POST is not
    // refused. Each try takes the object lock afresh and clears the marker only
    // while it still belongs to this attempt.
    pub fn recover_restore_status(&self, bucket: &str, object: &str, options: ObjectOptions) {
        let pools = self.arc();
        let (bucket, object) = (bucket.to_string(), object.to_string());
        tokio::spawn(async move { pools.reset_restore_status_with_retries(&bucket, &object, &options).await });
    }

    async fn reset_restore_status_with_retries(&self, bucket: &str, object: &str, options: &ObjectOptions) {
        let mut last_error: Option<Error> = None;
        let delays = self.deps.ilm.restore_recovery_delays.read().clone();
        for delay in delays {
            if !sleep_unless_cancelled(&self.deps.ilm.restore_shutdown, delay).await {
                return;
            }
            last_error = self.reset_restore_status(bucket, object, options).await.err();
            if last_error.is_none() {
                return;
            }
        }
        storage_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("Unable to clear the restore status of {}/{}({}): {}", bucket, object, options.version_id, last_error.unwrap())), &[]);
    }

    // resetRestoreStatus is one try of recoverRestoreStatus.
    pub async fn reset_restore_status(&self, bucket: &str, object: &str, options: &ObjectOptions) -> Result<()> {
        let ctx = GLOBAL_CONTEXT.with_timeout(*self.deps.ilm.restore_cleanup_timeout.read());
        let reset = self.reset_restore_status_with_context(&ctx, bucket, object, options).await;
        ctx.cancel();
        reset
    }

    pub async fn reset_restore_status_with_context(&self, ctx: &Ctx, bucket: &str, object: &str, options: &ObjectOptions) -> Result<()> {
        let lock = self.restore_lock(bucket, object);
        let lock_context = lock.get_lock(ctx, &self.deps.operation_timeout).await?;
        // defer lk.Unlock(lkctx)
        let ctx = lock_context.context();

        let attempt = options.transition.attempt.clone();
        let version_id = attempt.as_ref().map_or_else(|| options.version_id.clone(), |attempt| attempt.version_id.clone());
        let version = VersionRef { bucket, object, version_id: &version_id };
        let mut reset: Result<()> = Ok(());
        for pool in self.server_pools.iter() {
            let cleared = pool.get_hashed_set(object).clear_restore_status(&ctx, version, attempt.as_deref()).await;
            if let Err(error) = cleared
                && !version_is_gone(&error) {
                    reset = Err(error);
                    break;
                }
        }
        lock.unlock_exclusive(lock_context);
        reset
    }
}
