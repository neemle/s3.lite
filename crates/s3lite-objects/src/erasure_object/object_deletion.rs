use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::VersionRef;
use crate::internal::bucket::lifecycle;
use crate::erasure_object::info_version::count_online_disks;
use crate::erasure_object::delete_version::{is_version_or_object_not_found, lifecycle_not_applicable};
use crate::erasure_object::disk_set::DiskSet;
use crate::erasure_object::expiry_rules::ExpiryRules;
use crate::erasure_object::delete_target::DeleteTarget;

// One delete of an object (or a version of it) from an erasure set.
pub(super) struct ObjectDeletion<'a> {
    pub(super) erasure_objects: &'a ErasureObjects,
    pub(super) bucket: &'a str,
    pub(super) object: &'a str,
    pub(super) options: ObjectOptions,
    // Present for an ILM expiry whose bucket has a lifecycle configuration.
    pub(super) rules: Option<ExpiryRules>,
    pub(super) storage_disks: DiskSet,
    // An ILM version expiry that the pools checked with the versions in all
    // pools; the set still guards the protection it reads, see
    // checkedExpiryRefused.
    pub(super) checked_expiry: bool,
}

impl<'a> ObjectDeletion<'a> {
pub(super) async fn new(erasure_objects: &'a ErasureObjects, bucket: &'a str, object: &'a str, options: ObjectOptions) -> Result<Self> {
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

pub(super) async fn load_rules(erasure_objects: &ErasureObjects, bucket: &str, options: &ObjectOptions) -> Result<Option<ExpiryRules>> {
        if !options.expiration.expire {
            return Ok(None);
        }
        let deps = &erasure_objects.deps;
        // Check if the current bucket has a configured lifecycle policy
        let lifecycle = match deps.ilm.lifecycle_sys().get_value(bucket).await {
            Ok(lifecycle) => Some(lifecycle),
            Err(error) if s3lite_errkit::find::<_, BucketLifecycleNotFound>(&error).is_some() => None,
            Err(error) => return Err(error),
        };
        let retention = deps.buckets.bucket_object_lock_sys.get_value(bucket).await?;
        let replication = get_replication_config(deps.buckets, &GLOBAL_CONTEXT, bucket).await?;
        Ok(lifecycle.map(|lifecycle| ExpiryRules { lifecycle, retention, replication }))
    }

pub(super) async fn run(&mut self) -> Result<ObjectInfo> {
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

pub(super) fn object_error(&self, error: Error) -> Error {
        to_object_err(error, &[self.bucket, self.object])
    }

pub(super) fn versioning(&self) -> bool {
        self.options.versioned || self.options.version_suspended
    }

// An unaddressed delete of a bucket without versioning: it targets the null version.
    pub(super) fn is_unaddressed_delete(&self) -> bool {
        !self.options.versioned && !self.options.delete_marker && self.options.version_id.is_empty()
    }

// The error of an expiry the rules do not allow: refused outright, or reported
    // as an absent version or object when it is the expiry of a restored copy.
    pub(super) fn refused_expiry(&self, version_id: &str) -> Error {
        if !self.options.transition.expire_restored {
            return lifecycle_not_applicable();
        }
        if !version_id.is_empty() {
            return VersionNotFound { bucket: self.bucket.to_string(), object: self.object.to_string(), version_id: version_id.to_string(), ..Default::default() }.into();
        }
        ObjectNotFound { bucket: self.bucket.to_string(), object: self.object.to_string(), ..Default::default() }.into()
    }

pub(super) async fn delete_prefix(&self) -> Result<ObjectInfo> {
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
    pub(super) async fn verify_prefix_expiry(&self, rules: &ExpiryRules) -> Result<()> {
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

pub(super) fn prefix_lookup_error(&self, error: Error) -> Error {
        if s3lite_errkit::find::<_, InsufficientReadQuorum>(&error).is_none() {
            return error;
        }
        // Add an MRF heal for next time.
        self.erasure_objects.add_partial(self.bucket, self.object, &self.options.version_id);
        InsufficientWriteQuorum::default().into()
    }

pub(super) async fn look_up(&self) -> Result<DeleteTarget> {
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
    pub(super) fn blind_delete_allowed(&self, error: &Error) -> Result<bool> {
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
    pub(super) async fn reject_missing(&self, error: Error) -> Error {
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
    pub(super) async fn check_restored_expiry(&self, target: &DeleteTarget) -> Result<()> {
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
        let restored = generation.fi.to_object_info(&HostDecrypter(self.erasure_objects.deps.host), self.bucket, self.object, self.versioning());
        if rules.restored_copy_expires(&restored).await { Ok(()) } else { Err(lifecycle_not_applicable()) }
    }

pub(super) async fn evaluate_metadata(&mut self, target: &mut DeleteTarget) -> Result<()> {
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

pub(super) async fn check_locked_overwrite(&self, target: &DeleteTarget) -> Result<()> {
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
    pub(super) async fn protected_view(&self, target: &DeleteTarget) -> Result<(ObjectInfo, Option<s3lite_errkit::Shared>)> {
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
}
