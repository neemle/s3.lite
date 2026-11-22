use std::sync::Arc;
use s3lite_service_core::cmd::ErasureObjects;
use s3lite_service_core::cmd::Error;
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::InsufficientReadQuorum;
use s3lite_service_core::cmd::LifecycleError;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_service_core::cmd::Result;
use s3lite_ilm::VersionRef;
use s3lite_erasure_sets::audit_object_erasure_set;
use s3lite_service_core::cmd::checked_expiry_refused;
use s3lite_service_core::cmd::count_online_disks;
use s3lite_service_core::cmd::err_delete_all_unsupported;
use s3lite_service_core::cmd::eval_action_from_lifecycle;
use s3lite_service_core::cmd::get_replication_config;
use s3lite_types::cmd::is_err_object_not_found;
use s3lite_types::cmd::is_err_version_not_found;
use s3lite_types::reloc::misc::must_get_uuid;
use s3lite_service_core::cmd::refuse_locked_marker_overwrite;
use s3lite_ilm::restored_copy_expires;
use s3lite_types::cmd::to_object_err;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_bucket_rules::internal::bucket::replication;

type DiskSet = Vec<Option<Arc<dyn StorageAPI>>>;

fn lifecycle_not_applicable() -> Error {
    anyhow::Error::new(LifecycleError::LifecycleNotApplicable)
}

fn is_version_or_object_not_found(error: &Error) -> bool {
    is_err_version_not_found(error) || is_err_object_not_found(error)
}

// The lifecycle, retention and replication rules of the bucket an expiry is checked against.
struct ExpiryRules {
    lifecycle: lifecycle::Lifecycle,
    retention: lock::Retention,
    replication: Option<replication::Config>,
}

impl ExpiryRules {
    async fn evaluate(&self, object_info: &ObjectInfo) -> lifecycle::Event {
        eval_action_from_lifecycle(&GLOBAL_CONTEXT, self.lifecycle.clone(), self.retention.clone(), self.replication.as_ref(), object_info.clone()).await
    }

    async fn restored_copy_expires(&self, object_info: &ObjectInfo) -> bool {
        restored_copy_expires(&GLOBAL_CONTEXT, &self.lifecycle, self.retention.clone(), self.replication.as_ref(), object_info).await
    }

    fn checked_expiry_refused(&self, object_info: &ObjectInfo, options: &ObjectOptions) -> bool {
        checked_expiry_refused(&self.lifecycle, &self.retention, &self.replication, object_info, &options.expiration.approved_protection)
    }
}

// What the lookup of the object to delete found.
struct DeleteTarget {
    info: ObjectInfo,
    error: Option<s3lite_errkit::Shared>,
    // For delete marker replication, the version being replicated does not exist on disk.
    version_found: bool,
}

// How the delete is carried out on the drives.
struct DeleteMode {
    mark_delete: bool,
    delete_marker: bool,
}

// One delete of an object (or a version of it) from an erasure set.
struct ObjectDeletion<'a> {
    erasure_objects: &'a ErasureObjects,
    bucket: &'a str,
    object: &'a str,
    options: ObjectOptions,
    // Present for an ILM expiry whose bucket has a lifecycle configuration.
    rules: Option<ExpiryRules>,
    storage_disks: DiskSet,
    // An ILM version expiry that the pools checked with the versions in all
    // pools; the set still guards the protection it reads, see
    // checkedExpiryRefused.
    checked_expiry: bool,
}

impl<'a> ObjectDeletion<'a> {
    async fn new(erasure_objects: &'a ErasureObjects, bucket: &'a str, object: &'a str, options: ObjectOptions) -> Result<Self> {
        let checked_expiry = options.expiration.expire && options.expiration.checked_all_pools && !options.version_id.is_empty() && !options.transition.expire_restored;
        let rules = Self::load_rules(erasure_objects, bucket, &options).await?;
        let deletion = ObjectDeletion { erasure_objects, bucket, object, options, rules, storage_disks: erasure_objects.get_disks(), checked_expiry };
        // expiration attempted on a bucket with no lifecycle
        // rules shall be rejected.
        if deletion.options.expiration.expire && deletion.rules.is_none() {
            return Err(deletion.refused_expiry(&deletion.options.version_id));
        }
        Ok(deletion)
    }

    async fn load_rules(erasure_objects: &ErasureObjects, bucket: &str, options: &ObjectOptions) -> Result<Option<ExpiryRules>> {
        if !options.expiration.expire {
            return Ok(None);
        }
        let deps = &erasure_objects.deps;
        // Check if the current bucket has a configured lifecycle policy
        let lifecycle = match deps.ilm.lifecycle_sys.get_value(bucket).await {
            Ok(lifecycle) => Some(lifecycle),
            Err(error) if s3lite_errkit::find::<_, BucketLifecycleNotFound>(&error).is_some() => None,
            Err(error) => return Err(error),
        };
        let retention = deps.buckets.bucket_object_lock_sys.get_value(bucket).await?;
        let replication = get_replication_config(deps.buckets, &GLOBAL_CONTEXT, bucket).await?;
        Ok(lifecycle.map(|lifecycle| ExpiryRules { lifecycle, retention, replication }))
    }

    async fn run(&mut self) -> Result<ObjectInfo> {
        if self.options.delete_prefix {
            return self.delete_prefix().await;
        }
        let mut target = self.look_up().await?;
        self.check_restored_expiry(&target).await?;
        self.evaluate_metadata(&mut target).await?;
        self.check_locked_overwrite(&target).await?;
        self.check_expiry_still_due(&target).await?;
        let mode = self.delete_mode(&target);
        let result = self.delete_version(&target, mode).await;
        // attempt a heal before returning if there are offline disks
        // for both del marker and permanent delete situations.
        self.erasure_objects.add_partial_if_offline(self.bucket, self.object, &self.options.version_id, &self.storage_disks);
        result
    }

    fn object_error(&self, error: Error) -> Error {
        to_object_err(error, &[self.bucket, self.object])
    }

    fn versioning(&self) -> bool {
        self.options.versioned || self.options.version_suspended
    }

    // An unaddressed delete of a bucket without versioning: it targets the null version.
    fn is_unaddressed_delete(&self) -> bool {
        !self.options.versioned && !self.options.delete_marker && self.options.version_id.is_empty()
    }

    // The error of an expiry the rules do not allow: refused outright, or reported
    // as an absent version or object when it is the expiry of a restored copy.
    fn refused_expiry(&self, version_id: &str) -> Error {
        if !self.options.transition.expire_restored {
            return lifecycle_not_applicable();
        }
        if !version_id.is_empty() {
            return VersionNotFound { bucket: self.bucket.to_string(), object: self.object.to_string(), version_id: version_id.to_string(), ..Default::default() }.into();
        }
        ObjectNotFound { bucket: self.bucket.to_string(), object: self.object.to_string(), ..Default::default() }.into()
    }

    async fn delete_prefix(&self) -> Result<ObjectInfo> {
        // The rules are loaded for an expiry only, and an expiry without rules is refused when the deletion is made.
        if let Some(rules) = &self.rules {
            self.verify_prefix_expiry(rules).await?;
        } // Delete marker and any latest that qualifies shall be expired permanently.
        match self.erasure_objects.delete_prefix(self.bucket, self.object).await {
            Ok(()) => Ok(ObjectInfo::default()),
            Err(error) => Err(self.object_error(error)),
        }
    }

    // Expire all versions expiration must still verify the state() on disk
    // via a getObjectInfo() call as follows, any read quorum issues we
    // must not proceed further for safety reasons. attempt a MRF heal
    // while we see such quorum errors.
    async fn verify_prefix_expiry(&self, rules: &ExpiryRules) -> Result<()> {
        let (info, _, error) = self.erasure_objects.get_object_info_and_quorum(self.bucket, self.object, &self.options).await;
        if let Some(error) = error {
            return if info.name.is_empty() { Err(self.prefix_lookup_error(error)) } else { Ok(()) };
        }
        // Add protection and re-verify the ILM rules for qualification
        // based on the latest objectInfo and see if the object still
        // qualifies for deletion.
        let action = rules.evaluate(&info).await.action;
        // opts.DeletePrefix is used only in the lifecycle Expiration actions of all versions;
        // otherwise the object has been modified since lifecycle action was previously evaluated.
        if action == lifecycle::DELETE_ALL_VERSIONS_ACTION || action == lifecycle::DEL_MARKER_DELETE_ALL_VERSIONS_ACTION {
            return Ok(());
        }
        Err(self.refused_expiry(&info.version_id))
    }

    fn prefix_lookup_error(&self, error: Error) -> Error {
        if s3lite_errkit::find::<_, InsufficientReadQuorum>(&error).is_none() {
            return error;
        }
        // Add an MRF heal for next time.
        self.erasure_objects.add_partial(self.bucket, self.object, &self.options.version_id);
        InsufficientWriteQuorum::default().into()
    }

    async fn look_up(&self) -> Result<DeleteTarget> {
        let (info, _, error) = self.erasure_objects.get_object_info_and_quorum(self.bucket, self.object, &self.options).await;
        let Some(error) = error else {
            return Ok(DeleteTarget { info, error: None, version_found: true });
        };
        if !info.name.is_empty() {
            return Ok(DeleteTarget { info, error: Some(s3lite_errkit::Shared::new(error)), version_found: true });
        }
        let blind_delete = self.blind_delete_allowed(&error)?;
        // For delete marker replication, versionID being replicated will not exist on disk
        if !self.options.delete_marker && !blind_delete {
            return Err(self.reject_missing(error).await);
        }
        // The failure is handed to the callbacks and kept for the lock checks: share it.
        Ok(DeleteTarget { info, error: Some(s3lite_errkit::Shared::new(error)), version_found: !self.options.delete_marker })
    }

    // Without read quorum an unversioned object may still be deleted blindly, if there is write quorum.
    fn blind_delete_allowed(&self, error: &Error) -> Result<bool> {
        if s3lite_errkit::find::<_, InsufficientReadQuorum>(error).is_none() {
            return Ok(false);
        }
        // A restored-copy expiry needs fresh metadata to confirm its target
        // and deadline, a checked expiry to guard its protection; ordinary
        // unversioned DELETE may still try a blind delete.
        let options = &self.options;
        let disks = &self.storage_disks;
        if options.transition.expire_restored || self.checked_expiry || self.versioning() || options.refuse_locked_overwrite || count_online_disks(disks) < disks.len() / 2 + 1 {
            // Add an MRF heal for next time.
            self.erasure_objects.add_partial(self.bucket, self.object, &options.version_id);
            return Err(InsufficientWriteQuorum::default().into());
        }
        Ok(true)
    }

    // The error to return for a lookup that failed: a purge of an absent version reports its own verdict.
    async fn reject_missing(&self, error: Error) -> Error {
        if self.options.is_version_purge() && is_version_or_object_not_found(&error)
            && let Err(purge_error) = self.erasure_objects.check_purge_absent(&GLOBAL_CONTEXT, self.bucket, self.object, &self.options.version_id).await
        {
            return purge_error;
        }
        error
    }

    // A restored copy expires only by its own reason, decided on the
    // version's authoritative generation: a drive that missed a renewal or a
    // later POST must not authorize removing the cache, nor drives that
    // disagree on the restore status. Another lifecycle deletion falling due,
    // or the all-pools check of an ordinary expiry, does not stand in for it.
    async fn check_restored_expiry(&self, target: &DeleteTarget) -> Result<()> {
        let options = &self.options;
        if !options.transition.expire_restored {
            return Ok(());
        }
        // A queued null restore may now address a replacement delete marker.
        // Such errors carry ObjectInfo, but never authorize cache cleanup.
        if target.error.is_some() || target.info.delete_marker {
            return Err(VersionNotFound { bucket: self.bucket.to_string(), object: self.object.to_string(), version_id: options.version_id.clone(), ..Default::default() }.into());
        }
        let generation = match self.erasure_objects.read_restore_generation(&GLOBAL_CONTEXT, VersionRef { bucket: self.bucket, object: self.object, version_id: &options.version_id }).await {
            Ok(generation) if !generation.split && !generation.fi.deleted => generation,
            _ => return Err(lifecycle_not_applicable()),
        };
        let Some(rules) = &self.rules else {
            return Err(lifecycle_not_applicable());
        };
        let restored = generation.fi.to_object_info(self.erasure_objects.deps.cfg, self.bucket, self.object, self.versioning());
        if rules.restored_copy_expires(&restored).await { Ok(()) } else { Err(lifecycle_not_applicable()) }
    }

    async fn evaluate_metadata(&mut self, target: &mut DeleteTarget) -> Result<()> {
        let Some(eval_fn) = self.options.eval_metadata_fn.clone() else {
            return Ok(());
        };
        let (updated, decision, eval_error) = eval_fn(std::mem::take(&mut target.info), target.error.as_ref().map(s3lite_errkit::Shared::error)).await;
        target.info = updated;
        if let Some(error) = eval_error {
            return Err(error);
        }
        if decision.replicate_any() {
            let version_id = self.options.version_id.clone();
            self.options.set_delete_replication_state(decision, &version_id);
            target.info.replication_decision = self.options.delete_replication.replicate_decision_str.clone();
        }
        Ok(())
    }

    async fn check_locked_overwrite(&self, target: &DeleteTarget) -> Result<()> {
        let options = &self.options;
        let (info, error) = self.protected_view(target).await?;
        if let Some(bypass) = &options.eval_retention_bypass_fn {
            bypass(info, error.as_ref().map(s3lite_errkit::Shared::error)).await?;
        } else if options.refuse_locked_overwrite && self.is_unaddressed_delete() {
            refuse_locked_marker_overwrite(&GLOBAL_CONTEXT, ObjectRef::new(self.bucket, self.object), NULL_VERSION_ID, &info, error.as_ref())?;
        }
        // A delete marker that names a stored version replaces it.
        if options.refuse_locked_overwrite && options.delete_marker && !options.version_id.is_empty() {
            refuse_locked_marker_overwrite(&GLOBAL_CONTEXT, ObjectRef::new(self.bucket, self.object), &options.version_id, &target.info, target.error.as_ref())?;
        }
        Ok(())
    }

    // When versioning is disabled or suspended for this key, an unaddressed
    // delete overwrites or removes the null version even if a newer non-null
    // version is returned as latest by the lookup: that is the version the protection looks at.
    async fn protected_view(&self, target: &DeleteTarget) -> Result<(ObjectInfo, Option<s3lite_errkit::Shared>)> {
        let options = &self.options;
        let protects = options.eval_retention_bypass_fn.is_some() || options.refuse_locked_overwrite;
        let non_null_latest = target.error.is_none() && !target.info.version_id.is_empty() && target.info.version_id != NULL_VERSION_ID;
        if !(self.is_unaddressed_delete() && protects && non_null_latest) {
            return Ok((target.info.clone(), target.error.clone()));
        }
        let mut null_options = options.clone();
        null_options.version_id = NULL_VERSION_ID.to_string();
        let (info, _, error) = self.erasure_objects.get_object_info_and_quorum(self.bucket, self.object, &null_options).await;
        let error = error.map(s3lite_errkit::Shared::new);
        if error.as_deref().is_some_and(|error| s3lite_errkit::find::<_, InsufficientReadQuorum>(error).is_some()) && options.refuse_locked_overwrite {
            self.erasure_objects.add_partial(self.bucket, self.object, NULL_VERSION_ID);
            return Err(InsufficientWriteQuorum::default().into());
        }
        Ok((info, error))
    }

    // The lifecycle action must still be due on the object as it is now.
    async fn check_expiry_still_due(&self, target: &DeleteTarget) -> Result<()> {
        let Some(rules) = &self.rules else {
            return Ok(());
        };
        if self.options.expiration.checked_all_pools {
            let refused = self.checked_expiry && rules.checked_expiry_refused(&target.info, &self.options);
            return if refused { Err(lifecycle_not_applicable()) } else { Ok(()) };
        }
        if target.error.is_some() {
            return Ok(());
        }
        let action = rules.evaluate(&target.info).await.action;
        if action == lifecycle::NONE_ACTION || action == lifecycle::TRANSITION_ACTION || action == lifecycle::TRANSITION_VERSION_ACTION {
            return Err(self.refused_expiry(&target.info.version_id));
        }
        Ok(())
    }

    // Determine whether to mark object deleted for replication; the delete marker defaults to true if object is under versioning.
    fn delete_mode(&self, target: &DeleteTarget) -> DeleteMode {
        let options = &self.options;
        let mut mode = DeleteMode { mark_delete: !target.info.version_id.is_empty(), delete_marker: options.versioned };
        if !options.version_id.is_empty() {
            // case where replica version needs to be deleted on target cluster
            let replica_delete = target.version_found && options.delete_marker_replication_status() == *replication::REPLICA;
            let nothing_pending = options.version_purge_status().empty() && options.delete_marker_replication_status().empty();
            let purge_complete = options.version_purge_status() == *replication::VERSION_PURGE_COMPLETE;
            if replica_delete || nothing_pending || purge_complete {
                mode.mark_delete = false;
            }
            // Since VersionPurgeStatus() is already set, we can let the lower layers decide
            // this: a version purge in progress must not end up creating a spurious new delete marker.
            if target.version_found && (!target.info.version_purge_status.empty() || !target.info.delete_marker) {
                mode.delete_marker = false;
            }
        }
        if options.data_movement && options.delete_marker {
            // Moving a null marker replaces any older null data/marker. Moving
            // a UUID marker preserves it on retries instead of purging it.
            mode = DeleteMode { mark_delete: options.version_id != NULL_VERSION_ID, delete_marker: true };
        }
        if options.is_version_purge() {
            // A delete marker describes the version being removed; it is not an
            // instruction to create that marker on disks which already lack it.
            mode = DeleteMode { mark_delete: false, delete_marker: false };
        }
        mode
    }

    // The file info that describes the removal of the version.
    fn removal_file_info(&self, mode: &DeleteMode, creates_marker: bool) -> FileInfo {
        let options = &self.options;
        let mut file_info = FileInfo {
            name: self.object.to_string(),
            version_id: options.version_id.clone(),
            mark_deleted: mode.mark_delete,
            deleted: mode.delete_marker,
            mod_time: if options.m_time.is_zero() { utc_now() } else { options.m_time },
            replication_state: options.delete_replication.clone(),
            transition_status: options.transition.status.clone(),
            expire_restored: options.transition.expire_restored,
            ..Default::default()
        };
        file_info.set_tier_free_version_id(&must_get_uuid());
        if options.skip_free_version {
            file_info.set_skip_tier_free_version();
        }
        if creates_marker && options.versioned && file_info.version_id.is_empty() {
            file_info.version_id = must_get_uuid();
        }
        file_info
    }

    async fn delete_version(&self, target: &DeleteTarget, mut mode: DeleteMode) -> Result<ObjectInfo> {
        let options = &self.options;
        let purge = options.is_version_purge();
        let creates_marker = mode.mark_delete && self.versioning();
        if creates_marker && !mode.delete_marker {
            // versioning suspended means we add `null` version as
            // delete marker, if its not decided already.
            mode.delete_marker = options.version_suspended && options.version_id.is_empty();
        }
        let file_info = self.removal_file_info(&mode, creates_marker);
        // Add a delete marker, or delete the object version on all disks.
        self.erasure_objects.delete_object_version(ObjectRef::new(self.bucket, self.object), &file_info, options.delete_marker, purge).await.map_err(|error| self.object_error(error))?;
        let mut info = file_info.to_object_info(self.erasure_objects.deps.cfg, self.bucket, self.object, self.versioning());
        if creates_marker {
            info.replication_decision = target.info.replication_decision.clone();
        } else if purge {
            // Preserve the DELETE response's identity without reusing it as a disk
            // instruction to create a marker. The lookup also exposes a data
            // version pending purge as deleted for visibility; only a stored
            // marker, which carries no erasure layout, is reported as one.
            info.delete_marker = target.info.delete_marker && target.info.data_blocks == 0;
        }
        Ok(info)
    }
}

impl ErasureObjects {
    // DeleteObject - deletes an object, this call doesn't necessary reply
    // any error as it is not necessary for the handler to reply back a
    // response to the client request.
    // TODO(port): Go returns objInfo alongside several error paths (e.g. `return goi, LifecycleError::LifecycleNotApplicable`); only the error is returned here.
    pub async fn delete_object(&self, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if options.delete_all_versions {
            return Err(err_delete_all_unsupported());
        }
        if !options.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "DeleteObject", object, self);
        }
        ObjectDeletion::new(self, bucket, object, options).await?.run().await
    }
}
