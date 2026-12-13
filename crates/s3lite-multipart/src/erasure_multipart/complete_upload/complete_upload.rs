use crate::prelude::*;
use crate::*;
use base64::engine::general_purpose::STANDARD as StdEncoding;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::internal::crypto;
use crate::erasure_multipart::complete_upload::namespace_lock::NamespaceLock;
use crate::erasure_multipart::complete_upload::stored_upload::StoredUpload;
use crate::erasure_multipart::complete_upload::part_totals::PartTotals;
use crate::erasure_multipart::complete_upload::upload_encryption::UploadEncryption;
use crate::erasure_multipart::complete_upload::completion_checksum::CompletionChecksum;
use crate::erasure_multipart::parts_listing::PartsListing;
use crate::erasure_multipart::read_part::read_parts_with_reports;
use crate::erasure_multipart::parts_quorum::publish_lock_path;

/// One completion of a multipart upload: checks the parts the client names against the stored ones, builds the metadata of the
/// final object and renames the upload to its final location.
pub struct CompleteUpload<'a> {
    pub(super) set: &'a ErasureObjects,
    pub(super) upload: UploadRef<'a>,
    pub(super) parts: &'a [CompletePart],
    pub(super) options: ObjectOptions,
}

impl<'a> CompleteUpload<'a> {
pub(super) async fn run(mut self) -> Result<ObjectInfo> {
        // `defer ns.Unlock(lkctx)` is emulated by the explicit unlock after the body.
        let held = self.hold_precondition_lock().await?;
        let completed = self.complete_with_fixed_parts().await;
        if let Some((namespace_lock, lock_context)) = held {
            namespace_lock.unlock_exclusive(lock_context);
        }
        completed
    }

/// Completes while no part of the upload can be published.
    async fn complete_with_fixed_parts(&mut self) -> Result<ObjectInfo> {
        let path = publish_lock_path(self.upload.object, self.upload.upload_id);
        let publish_lock = self.set.new_ns_lock(self.upload.bucket, &path);
        let lock_context = publish_lock.get_lock(&GLOBAL_CONTEXT, &self.set.deps.operation_timeout).await?;
        let completed = self.complete().await;
        publish_lock.unlock_exclusive(lock_context);
        completed
    }

/// A precondition or a replica lock reconcile needs the object lock for the whole completion.
    pub(super) async fn hold_precondition_lock(&mut self) -> Result<Option<NamespaceLock>> {
        if (self.options.check_precond_fn.is_none() && !self.options.replica_lock_reconcile) || self.options.no_lock {
            return Ok(None);
        }
        let namespace_lock = self.set.new_ns_lock(self.upload.bucket, self.upload.object);
        let lock_context = namespace_lock.get_lock(&GLOBAL_CONTEXT, &self.set.deps.operation_timeout).await?;
        self.options.no_lock = true;
        Ok(Some((namespace_lock, lock_context)))
    }

pub(super) async fn complete(&mut self) -> Result<ObjectInfo> {
        self.set.check_write_precondition(self.upload.bucket, self.upload.object, &self.options).await?;
        let (mut file_info, parts_metadata) = self.set.existing_upload(self.upload, true).await?;
        self.reconcile_replica_lock(&mut file_info).await?;
        let mut stored = self.stored_upload(file_info, parts_metadata);

        let (stored_parts, reports) = self.read_stored_parts(&stored).await?;
        let mut checksum = CompletionChecksum::start(self.upload.bucket, &stored.file_info, &self.options)?;
        let encryption = self.prepare_encryption(&stored.file_info, &checksum).await?;
        self.record_stored_parts(&mut stored.file_info, &stored_parts)?;
        let holders = Self::keep_committers(&mut stored, &stored_parts, &reports);

        // Order online disks and parts metadata in accordance with distribution order.
        let (online_disks, parts_metadata) = shuffle_disks_and_parts_metadata_by_index(&stored.online_disks, &stored.parts_metadata, &stored.file_info);
        stored.online_disks = online_disks;
        stored.parts_metadata = parts_metadata;

        let (final_parts, totals) = self.validate_parts(&stored_parts, &mut checksum, &encryption)?;
        stored.file_info.parts = final_parts;
        checksum.verify_wanted(&self.options, self.parts.len())?;
        self.require_write_quorum(&stored, &holders)?;

        self.accept_replicated_checksum(&mut stored.file_info);
        if let Some(object_checksum) = checksum.object_checksum(&self.options) {
            stored.file_info.checksum = Some(object_checksum);
        }
        self.seal_metadata(&mut stored.file_info, &totals);
        self.share_metadata(&mut stored);

        let stale_parts = self.stored_part_numbers(&stored.file_info).await;
        let stale_paths = Self::part_paths_to_clean(&stored.upload_id_path, &stored.file_info.data_dir, &stale_parts, &stored.file_info);
        self.commit(stored, &holders, &stale_paths).await
    }

pub(super) fn stored_upload(&self, file_info: FileInfo, parts_metadata: Vec<FileInfo>) -> StoredUpload {
        StoredUpload {
            upload_id_path: self.set.get_upload_id_dir(self.upload.bucket, self.upload.object, self.upload.upload_id),
            online_disks: self.set.get_disks(),
            write_quorum: file_info.write_quorum(self.set.default_w_quorum() as isize),
            read_quorum: file_info.read_quorum(self.set.default_r_quorum() as isize),
            file_info,
            parts_metadata,
        }
    }

pub(super) fn object_info_getter(&self) -> ObjectInfoGetFn {
        self.options.replica_object_info.clone().unwrap_or_else(|| er_get_object_info_fn(self.set))
    }

/// Reconciles against the upload's persisted version, under the object lock.
    /// Multi-pool callers supply a resolver spanning all pools, including those
    /// draining their contents; the upload itself stays in its original pool.
    pub(super) async fn reconcile_replica_lock(&self, file_info: &mut FileInfo) -> Result<()> {
        if !self.options.replica_lock_reconcile {
            return Ok(());
        }
        let UploadRef { bucket, object, .. } = self.upload;
        // A persisted upload records the null version as an empty VersionID; look
        // it up as the null version so the reconcile reads the addressed version's
        // stored lock, not the latest version's.
        let version_id = if file_info.version_id.is_empty() { NULL_VERSION_ID.to_string() } else { file_info.version_id.clone() };
        let lookup = ObjectOptions { version_id, versioned: self.options.versioned, version_suspended: self.options.version_suspended, no_lock: true, ..Default::default() };
        match self.object_info_getter()(GLOBAL_CONTEXT.clone(), bucket.to_string(), object.to_string(), lookup).await {
            Ok(current) => {
                reconcile_stored_object_lock(&mut file_info.metadata, stored_object_lock_state(&current.user_defined));
                let tagging_timestamp = current.user_defined.get(&format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}")).cloned().unwrap_or_default();
                reconcile_stored_object_tags(&mut file_info.metadata, &current.user_tags, tagging_timestamp);
                Ok(())
            }
            // No existing version to order against: keep the upload's own accepted
            // lock, including a pre-upgrade upload that persisted values without
            // their ordering timestamps.
            Err(err) if is_err_version_not_found(&err) || is_err_object_not_found(&err) => Ok(()),
            Err(err) => Err(to_object_err(err, &[bucket, object])),
        }
    }

/// Reads the metadata of the parts the client names, from all drives.
    pub(super) async fn read_stored_parts(&self, stored: &StoredUpload) -> Result<(Vec<ObjectPartInfo>, Vec<Vec<Option<ObjectPartInfo>>>)> {
        let part_dir = path_join(&[&stored.upload_id_path, &stored.file_info.data_dir]) + SLASH_SEPARATOR;
        let part_meta_paths: Vec<String> = self.parts.iter().map(|part| path_join(&[&part_dir, &format!("part.{}.meta", part.part_number)])).collect();
        let part_numbers: Vec<i32> = self.parts.iter().map(|part| part.part_number).collect();
        // One answer for each path, in the order of the paths.
        read_parts_with_reports(&stored.online_disks, self.set.sys().multipart(), &part_meta_paths, &part_numbers, stored.read_quorum).await
    }

/// The part numbers the drives hold for this upload, which is more than the request names when the client leaves a part out.
/// A listing that fails leaves the cleanup to the parts the request names.
    pub(super) async fn stored_part_numbers(&self, file_info: &FileInfo) -> Vec<i32> {
        let mut numbers: Vec<i32> = self.parts.iter().map(|part| part.part_number).collect();
        let listing = PartsListing::new(self.set, self.upload, file_info);
        if let Ok(listed) = listing.part_numbers_after(0).await {
            for number in listed {
                if !numbers.contains(&number) {
                    numbers.push(number);
                }
            }
        }
        numbers.sort_unstable();
        numbers
    }

/// In case of encryption, the persisted part ETags don't match
    /// what we have sent to the client during PutObjectPart. The reason is
    /// that ETags are encrypted. Hence, the client will send a list of complete
    /// part ETags of which may not match the ETag of any part. For example
    ///   ETag (client):          30902184f4e62dd8f98f0aaff810c626
    ///   ETag (server-internal): 20000f00ce5dc16e3f3b124f586ae1d88e9caa1c598415c2759bbb50e84a59f630902184f4e62dd8f98f0aaff810c626
    ///
    /// Therefore, we adjust all ETags sent by the client to match what is stored
    /// on the backend.
    pub(super) async fn prepare_encryption(&mut self, file_info: &FileInfo, checksum: &CompletionChecksum) -> Result<UploadEncryption> {
        let UploadRef { bucket, object, .. } = self.upload;
        let (kind, _) = crypto::is_encrypted(&file_info.metadata);
        let mut object_key: Vec<u8> = Vec::new();
        if kind == crypto::SSEC && checksum.checksum_type.is_set() {
            object_key = self.customer_object_key(file_info).await?;
        } else if kind == crypto::S3 || kind == crypto::S3KMS {
            object_key = decrypt_object_meta_with(self.set.deps.host, &[], bucket, object, &file_info.metadata).await?;
        }
        if object_key.len() == 32 {
            let mut key = crypto::ObjectKey::default();
            key.0.copy_from_slice(&object_key);
            self.options.encrypt_fn = Some(metadata_encrypter(key));
        }
        Ok(UploadEncryption { object_key, is_sse_s3: kind == crypto::S3 })
    }

/// The object key of an SSE-C upload, unsealed with the key the request carries.
    pub(super) async fn customer_object_key(&self, file_info: &FileInfo) -> Result<Vec<u8>> {
        let Some(encrypt_fn) = &self.options.encrypt_fn else {
            return Err(anyhow::Error::new(crypto::SseError::MissingCustomerKey));
        };
        let base_key = encrypt_fn("", &[]);
        if base_key.len() != 32 {
            return Err(anyhow::Error::new(crypto::SseError::InvalidCustomerKey));
        }
        decrypt_object_meta_with(self.set.deps.host, &base_key, self.upload.bucket, self.upload.object, &file_info.metadata).await
    }

/// Adds the stored parts to the file info.
    pub(super) fn record_stored_parts(&self, file_info: &mut FileInfo, stored_parts: &[ObjectPartInfo]) -> Result<()> {
        for (requested, part) in self.parts.iter().zip(stored_parts) {
            if !part.error.is_empty() {
                let err = obj_part_to_part_err(part);
                bug_log_if(&GLOBAL_CONTEXT, &err, &[]);
                return Err(err);
            }

            if requested.part_number as usize != part.number {
                internal_log_if(
                    &GLOBAL_CONTEXT,
                    &anyhow!("part.{}.meta has incorrect corresponding part number: expected {}, got {}", requested.part_number, requested.part_number, part.number),
                    &[],
                );
                return Err(InvalidPart { part_number: part.number as i32, ..Default::default() }.into());
            }

            // Add the current part.
            file_info.add_object_part_info(ObjectPartInfo {
                number: part.number,
                e_tag: part.e_tag.clone(),
                size: part.size,
                actual_size: part.actual_size,
                mod_time: part.mod_time,
                index: part.index.clone(),
                checksums: part.checksums.clone().filter(|checksums| !checksums.is_empty()),
                ..Default::default()
            });
        }
        Ok(())
    }

/// Validates each part the client names and returns the parts of the final object with their sizes added up.
    pub(super) fn validate_parts(&self, stored_parts: &[ObjectPartInfo], checksum: &mut CompletionChecksum, encryption: &UploadEncryption) -> Result<(Vec<ObjectPartInfo>, PartTotals)> {
        let mut final_parts = Vec::with_capacity(self.parts.len());
        let mut totals = PartTotals { size: 0, actual_size: 0 };
        for (index, (part, expected)) in self.parts.iter().zip(stored_parts).enumerate() {
            let is_last = index + 1 == self.parts.len();
            let validated = Self::validate_part(part, expected, is_last, checksum, encryption)?;
            // Save for total object size and the consolidated actual size.
            totals.size += validated.size;
            totals.actual_size += validated.actual_size;
            final_parts.push(validated);
        }
        Ok((final_parts, totals))
    }

/// Checks one part the client names against the stored part (the one `record_stored_parts` found under the same number);
    /// returns the part the final object keeps.
    pub(super) fn validate_part(part: &CompletePart, expected: &ObjectPartInfo, is_last: bool, checksum: &mut CompletionChecksum, encryption: &UploadEncryption) -> Result<ObjectPartInfo> {
        let mut part = part.clone();

        // ensure that part ETag is canonicalized to strip off extraneous quotes
        part.e_tag = canonicalize_e_tag(&part.e_tag);
        let expected_e_tag = try_decrypt_e_tag(&encryption.object_key, &expected.e_tag, encryption.is_sse_s3);
        if expected_e_tag != part.e_tag {
            return Err(InvalidPart { part_number: part.part_number, exp_e_tag: expected_e_tag, got_e_tag: part.e_tag, ..Default::default() }.into());
        }

        checksum.check_part(&part, expected)?;

        // All parts except the last part has to be at least 5MB.
        if !is_last && !is_min_allowed_part_size(expected.actual_size) {
            return Err(PartTooSmall { part_number: part.part_number, part_size: expected.actual_size, part_e_tag: part.e_tag, ..Default::default() }.into());
        }

        Ok(ObjectPartInfo {
            number: part.part_number as usize,
            size: expected.size,
            actual_size: expected.actual_size,
            mod_time: expected.mod_time,
            index: expected.index.clone(),
            checksums: Default::default(), // Not transferred since we do not need it.
            ..Default::default()
        })
    }

/// Accepts the encrypted checksum from the incoming request.
    pub(super) fn accept_replicated_checksum(&mut self, file_info: &mut FileInfo) {
        let Some(encoded) = self.options.user_defined.remove(REPLICATION_SSEC_CHECKSUM_HEADER) else {
            return;
        };
        if let Ok(decoded) = StdEncoding.decode(&encoded) {
            file_info.checksum = Some(decoded);
        }
    }
}
