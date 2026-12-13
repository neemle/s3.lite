use crate::prelude::*;
use crate::*;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::internal::hash;
use s3lite_time::Timestamp;
use crate::erasure_multipart::complete_upload::stored_upload::StoredUpload;
use crate::erasure_multipart::complete_upload::part_totals::PartTotals;
use crate::erasure_multipart::complete_upload::complete_upload::CompleteUpload;
use crate::erasure_multipart::parts_quorum::may_commit;
use crate::erasure_multipart::complete_upload::part_holders::PartHolders;

impl<'a> CompleteUpload<'a> {
/// Leaves out of the commit the drives that hold another upload of a part or cannot tell; they are healed afterwards.
    /// Nothing is removed from them here. Returns which drives hold each part.
    pub(super) fn keep_committers(stored: &mut StoredUpload, published: &[ObjectPartInfo], reports: &[Vec<Option<ObjectPartInfo>>]) -> PartHolders {
        let holders = PartHolders::of(&stored.online_disks, published, reports);
        for (disk, report) in stored.online_disks.iter_mut().zip(reports) {
            if !may_commit(report, published) {
                *disk = None;
            }
        }
        holders
    }

    /// Refuses, before anything of the upload is removed, when fewer drives than the write quorum would commit some part.
    pub(super) fn require_write_quorum(&self, stored: &StoredUpload, holders: &PartHolders) -> Result<()> {
        if !holders.kept_by(&stored.online_disks, stored.write_quorum) {
            let UploadRef { bucket, object, .. } = self.upload;
            return Err(to_object_err(anyhow::Error::new(ErasureError::WriteQuorum), &[bucket, object]));
        }
        Ok(())
    }

/// Removes the internal headers and records the size, modification time, ETag and actual size of the final object.
    pub(super) fn seal_metadata(&self, file_info: &mut FileInfo, totals: &PartTotals) {
        // Remove superfluous internal headers.
        for header in [hash::SRV_MULTIPART_CHECKSUM.get(), hash::SRV_MULTIPART_CHECKSUM_TYPE.get(), MULTIPART_META_BUCKET, MULTIPART_META_OBJECT] {
            file_info.metadata.remove(header);
        }

        // Save the final object size and modtime.
        file_info.size = totals.size;
        file_info.mod_time = if timestamp_is_zero(&self.options.m_time) { self.set.deps.clock.now() } else { self.options.m_time };

        // Save successfully calculated md5sum.
        // for replica, newMultipartUpload would have already sent the replication ETag
        if file_info.metadata.get("etag").cloned().unwrap_or_default().is_empty() {
            let user_e_tag = self.options.user_defined.get("etag").cloned().unwrap_or_default();
            // fallback if not already calculated in handler.
            let e_tag = if user_e_tag.is_empty() { get_complete_multipart_md5(self.parts) } else { user_e_tag };
            file_info.metadata.insert("etag".to_string(), e_tag);
        }

        // Save the consolidated actual size.
        let actual_size_key = format!("{RESERVED_METADATA_PREFIX}actual-size");
        if self.options.replication_request {
            let replicated_size = self.options.user_defined.get(&format!("{RESERVED_METADATA_PREFIX}Actual-Object-Size")).cloned().unwrap_or_default();
            if !replicated_size.is_empty() {
                file_info.metadata.insert(actual_size_key, replicated_size);
            }
        } else {
            file_info.metadata.insert(actual_size_key, totals.actual_size.to_string());
        }

        if self.options.data_movement {
            file_info.set_data_mov();
        }
    }

/// Updates all erasure metadata, making sure to not modify fields like checksum which are different on each disk.
    pub(super) fn share_metadata(&self, stored: &mut StoredUpload) {
        let file_info = &stored.file_info;
        for metadata in stored.parts_metadata.iter_mut().filter(|metadata| metadata.is_valid()) {
            metadata.size = file_info.size;
            metadata.mod_time = file_info.mod_time;
            metadata.metadata = file_info.metadata.clone();
            metadata.parts = file_info.parts.clone();
            metadata.checksum = file_info.checksum.clone();
            metadata.versioned = self.options.versioned || self.options.version_suspended;
        }
    }

/// The part metadata files, and the part files the request left out, that are removed before the final rename.
    pub(super) fn part_paths_to_clean(upload_id_path: &str, data_dir: &str, stored_parts: &[i32], file_info: &FileInfo) -> Vec<String> {
        let mut paths: Vec<String> = Vec::with_capacity(stored_parts.len());
        for number in stored_parts {
            paths.push(path_join(&[upload_id_path, data_dir, &format!("part.{number}.meta")]));

            if object_part_index(&file_info.parts, i64::from(*number)) == -1 {
                // Delete the missing part files. e.g,
                // Request 1: NewMultipart
                // Request 2: PutObjectPart 1
                // Request 3: PutObjectPart 2
                // Request 4: CompleteMultipartUpload --part 2
                // N.B. 1st part is not present. This part should be removed from the storage.
                paths.push(path_join(&[upload_id_path, data_dir, &format!("part.{number}")]));
            }
        }
        paths
    }

/// Renames the upload to its final location under the object lock.
    pub(super) async fn commit(&self, stored: StoredUpload, holders: &PartHolders, stale_paths: &[String]) -> Result<ObjectInfo> {
        let UploadRef { bucket, object, .. } = self.upload;
        // `defer lk.Unlock(lkctx)` is emulated by the explicit unlock after the body.
        let held = if self.options.no_lock {
            None
        } else {
            let namespace_lock = self.set.new_ns_lock(bucket, object);
            let lock_context = namespace_lock.get_lock(&GLOBAL_CONTEXT, &self.set.deps.operation_timeout).await?;
            Some((namespace_lock, lock_context))
        };
        let upload_id_path = stored.upload_id_path.clone();
        let renamed = self.rename_into_place(stored, holders, stale_paths).await;
        if renamed.is_ok() {
            self.set.delete_all(self.set.sys().multipart(), &upload_id_path).await;
        }
        if let Some((namespace_lock, lock_context)) = held {
            namespace_lock.unlock_exclusive(lock_context);
        }
        renamed
    }

pub(super) async fn rename_into_place(&self, mut stored: StoredUpload, holders: &PartHolders, stale_paths: &[String]) -> Result<ObjectInfo> {
        let UploadRef { bucket, object, upload_id } = self.upload;
        self.check_overwrite_allowed(&stored.file_info).await?;
        if let Err(err) = self.set.check_replica_content(&StagedReplica { bucket, object, stage_bucket: self.set.sys().multipart(), stage_object: &stored.upload_id_path, metadata: &stored.parts_metadata, disks: &stored.online_disks, options: &self.options }).await {
            return Err(to_object_err(err, &[bucket, object]));
        }
        self.set.cleanup_multipart_path(stale_paths).await; // cleanup all part.N.meta, and skipped part.N's before final rename().

        // Rename the multipart object to final location. Every part must reach the write quorum on the drives that renamed.
        let quorum = stored.write_quorum;
        let renamed = rename_data_if(&stored.online_disks, &RenameMove { src: StoragePath::new(self.set.sys().multipart(), &stored.upload_id_path), dst: StoragePath::new(bucket, object) }, &stored.parts_metadata, quorum, |drives| holders.kept_by(drives, quorum)).await;
        let (online_disks, versions, old_data_dir) = renamed.map_err(|err| to_object_err(err, &[bucket, object, upload_id]))?;
        stored.online_disks = online_disks;

        if let Err(err) = self.set.commit_rename_data_dir(ObjectRef::new(bucket, object), &old_data_dir, &stored.online_disks, stored.write_quorum).await {
            return Err(to_object_err(err, &[bucket, object, upload_id]));
        }
        self.queue_partial_heal(&stored, &versions);
        self.queue_lacked_part_heal(&stored, holders);

        // Object info is the same in all disks, so we can pick the first meta from online disk.
        if let Some(index) = stored.online_disks.iter().position(|disk| disk.as_ref().is_some_and(|disk| disk.is_online())) {
            stored.file_info = stored.parts_metadata[index].clone();
        }

        // we are adding a new version to this object under the namespace lock, so this is the latest version.
        stored.file_info.is_latest = true;

        // Success, return object info.
        Ok(stored.file_info.to_object_info(&HostDecrypter(self.set.deps.host), bucket, object, self.options.versioned || self.options.version_suspended))
    }

/// Queues a heal of the object when some drives missed the rename.
    pub(super) fn queue_partial_heal(&self, stored: &StoredUpload, versions: &[u8]) {
        if self.options.speedtest {
            return;
        }
        let UploadRef { bucket, object, .. } = self.upload;
        if !versions.is_empty() {
            self.set.deps.heal.add_partial_op(PartialOperation {
                bucket: bucket.to_string(),
                object: object.to_string(),
                queued: Timestamp::now(),
                versions: versions.to_vec(),
                set_index: self.set.set_index as isize,
                pool_index: self.set.pool_index as isize,
                ..Default::default()
            });
        } else if stored.online_disks.iter().any(|disk| !disk.as_ref().is_some_and(|disk| disk.is_online())) {
            // Check if there is any offline disk and add it to the MRF list
            self.set.add_partial(bucket, object, &stored.file_info.version_id);
        }
    }

/// Queues a heal of the object when a drive that committed lacks a part.
    fn queue_lacked_part_heal(&self, stored: &StoredUpload, holders: &PartHolders) {
        if !self.options.speedtest && holders.lacked_by(&stored.online_disks) {
            self.set.add_partial(self.upload.bucket, self.upload.object, &stored.file_info.version_id);
        }
    }

/// Refuses to replace a locked version, or an existing version of the same id.
    pub(super) async fn check_overwrite_allowed(&self, file_info: &FileInfo) -> Result<()> {
        let UploadRef { bucket, object, .. } = self.upload;
        if self.options.refuse_locked_overwrite {
            let checked = check_version_locked_for_overwrite(&GLOBAL_CONTEXT, self.set.sys(), (bucket, object, &file_info.version_id), &self.object_info_getter(), self.options.transition.clone()).await;
            checked.map_err(|err| to_object_err(err, &[bucket, object]))?;
        }
        if self.options.replication_request || self.options.replica_lock_reconcile || self.options.data_movement {
            return Ok(());
        }
        if file_info.version_id.is_empty() || file_info.version_id == NULL_VERSION_ID {
            let checked = check_object_locked_for_overwrite(self.set.deps.object_lock(), &GLOBAL_CONTEXT, (self.set.sys(), bucket, object), &self.object_info_getter()).await;
            return checked.map_err(|err| to_object_err(err, &[bucket, object]));
        }
        self.check_version_absent(file_info).await
    }

pub(super) async fn check_version_absent(&self, file_info: &FileInfo) -> Result<()> {
        let UploadRef { bucket, object, .. } = self.upload;
        let probe = ObjectOptions { version_id: file_info.version_id.clone(), versioned: self.options.versioned, version_suspended: self.options.version_suspended, no_lock: true, ..Default::default() };
        match self.object_info_getter()(GLOBAL_CONTEXT.clone(), bucket.to_string(), object.to_string(), probe).await {
            Ok(_) => Err(to_object_err(anyhow::Error::new(AuthTokenError::Authentication), &[bucket, object])),
            Err(err) if is_err_method_not_allowed(&err) => Err(to_object_err(anyhow::Error::new(AuthTokenError::Authentication), &[bucket, object])),
            Err(err) if is_err_version_not_found(&err) || is_err_object_not_found(&err) => Ok(()),
            Err(err) => Err(to_object_err(err, &[bucket, object])),
        }
    }
}
