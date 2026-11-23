use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::locking::RWLocker;
use crate::erasure_multipart::part_01_io_writer::{
    ErasureObjectsErasureMultipart2, MULTIPART_META_BUCKET, MULTIPART_META_OBJECT,
};
use crate::erasure_multipart::part_03_impl_erasure_objects::ErasureObjectsErasureMultipart4;
use crate::erasure_multipart::part_05_impl_erasure_objects::{obj_part_to_part_err, read_parts};
use s3lite_erasure::cmd::{object_part_index, shuffle_disks_and_parts_metadata_by_index};
use s3lite_heal::mrf::MrfQueue;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_objects::erasure::ErasureObjects;
use s3lite_objects::erasure_audit::audit_object_erasure_set;
use s3lite_objects::erasure_object::{ObjectInfoGetFn, er_get_object_info_fn, rename_data};
use s3lite_objects::object_tag_revision::reconcile_stored_object_tags;
use s3lite_objects::replica_content::StagedReplica;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef, UploadRef};
use s3lite_ports::ports::storage::{RenameMove, StorageAPI, StoragePath};
use s3lite_rpc_proto::cmd::AuthTokenError;
use s3lite_service_core::cmd::{
    BucketMetadataStore, HostDecrypter, canonicalize_e_tag, check_object_locked_for_overwrite,
    check_version_locked_for_overwrite, decrypt_object_meta_with, get_complete_multipart_md5,
    internal_log_if, is_min_allowed_part_size, lookup, metadata_encrypter,
    reconcile_stored_object_lock, stored_object_lock_state, timestamp_is_zero, try_decrypt_e_tag,
};
use s3lite_service_core::cmd::heal_types::PartialOperation;
use s3lite_service_core::cmd::hub_ports::{NotificationRules, PoolsMaintenance, RemoteTargetAdministration};
use s3lite_service_core::cmd::logging::bug_log_if;
use s3lite_types::cmd::{
    CompletePart, FileInfo, HTTPRangeSpecMethods, InvalidArgument, InvalidPart, ObjectInfo,
    ObjectPartInfo, PartTooSmall, complete_multipart_checksum_mismatch,
    complete_multipart_checksum_type_mismatch, is_err_method_not_allowed, is_err_object_not_found,
    is_err_version_not_found, missing_part_checksum, to_object_err,
};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::replication::{REPLICATION_SSEC_CHECKSUM_HEADER, TAGGING_TIMESTAMP};
use s3lite_types::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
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
use crate::internal::crypto;
use crate::internal::hash;
use anyhow::anyhow;
use s3lite_service_core::prelude::Result;
use std::collections::HashMap;
use std::sync::Arc;
use base64::engine::general_purpose::STANDARD as StdEncoding;
use s3lite_time::Timestamp;

pub type DiskList = Vec<Option<Arc<dyn StorageAPI>>>;
pub type NamespaceLock = (Arc<dyn RWLocker>, LockContext);

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureMultipart1 {
    // CompleteMultipartUpload - completes an ongoing multipart
    // transaction after receiving all the parts indicated by the client.
    // Returns an md5sum calculated by concatenating all the individual
    // md5sums of all the parts.
    //
    // Implements S3 compatible Complete multipart API.
    async fn complete_multipart_upload(&self, upload: UploadRef<'_>, parts: &[CompletePart], options: ObjectOptions) -> Result<ObjectInfo>;
}

impl ErasureObjectsErasureMultipart1 for ErasureObjects {
    // CompleteMultipartUpload - completes an ongoing multipart
    // transaction after receiving all the parts indicated by the client.
    // Returns an md5sum calculated by concatenating all the individual
    // md5sums of all the parts.
    //
    // Implements S3 compatible Complete multipart API.
    async fn complete_multipart_upload(&self, upload: UploadRef<'_>, parts: &[CompletePart], options: ObjectOptions) -> Result<ObjectInfo> {
        if !options.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "CompleteMultipartUpload", upload.object, self);
        }
        CompleteUpload { set: self, upload, parts, options }.run().await
    }
}

/// The metadata of an upload as the drives hold it.
pub struct StoredUpload {
    file_info: FileInfo,
    parts_metadata: Vec<FileInfo>,
    online_disks: DiskList,
    upload_id_path: String,
    write_quorum: isize,
    read_quorum: isize,
}

/// The sums of the parts a completion keeps.
pub struct PartTotals {
    size: i64,
    actual_size: i64,
}

/// The key that decrypts the ETags of the parts of an encrypted upload.
pub struct UploadEncryption {
    object_key: Vec<u8>,
    is_sse_s3: bool,
}

/// The checksum of a completion: the type set when the upload started, and what the parts add up to.
pub struct CompletionChecksum {
    checksum_type: hash::ChecksumType,
    combined: Vec<u8>,
    checksum: hash::Checksum,
}

impl CompletionChecksum {
    /// Takes the checksum type set when the upload started and checks it against what the request wants.
    fn start(bucket: &str, file_info: &FileInfo, options: &ObjectOptions) -> Result<Self> {
        let mut checksum_type = hash::ChecksumType::default();
        let recorded_algorithm = file_info.metadata.get(hash::SRV_MULTIPART_CHECKSUM).cloned().unwrap_or_default();
        if !recorded_algorithm.is_empty() {
            checksum_type = hash::new_checksum_type(&recorded_algorithm, &file_info.metadata.get(hash::SRV_MULTIPART_CHECKSUM_TYPE).cloned().unwrap_or_default());
            Self::check_wanted(bucket, file_info, options, checksum_type | hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART)?;
            checksum_type |= hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART;
        }
        Ok(Self { checksum_type, combined: Vec::new(), checksum: hash::Checksum { type_: checksum_type, ..Default::default() } })
    }

    /// Checks the checksum algorithm and type the request wants against the ones of the upload.
    fn check_wanted(bucket: &str, file_info: &FileInfo, options: &ObjectOptions, expected_type: hash::ChecksumType) -> Result<()> {
        if let Some(wanted) = &options.want_checksum {
            let provided_type = wanted.type_ | hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART;
            if provided_type.base() != expected_type.base() {
                let mismatch = anyhow!("checksum algorithm mismatch. got {:?} expected {:?}", provided_type.string(), expected_type.string());
                return Err(InvalidArgument { bucket: bucket.to_string(), object: file_info.name.clone(), err: Some(mismatch.into()), ..Default::default() }.into());
            }
        }
        if !options.want_checksum_type.is_empty() && options.want_checksum_type != expected_type.obj_type() {
            return Err(complete_multipart_checksum_type_mismatch(&options.want_checksum_type, &expected_type.obj_type()));
        }
        Ok(())
    }

    /// Checks the checksum the client sent for one part against the stored one and adds it to the combined checksum.
    fn check_part(&mut self, part: &CompletePart, expected: &ObjectPartInfo) -> Result<()> {
        if !self.checksum_type.is_set() {
            return Ok(());
        }
        let type_name = self.checksum_type.string();
        let stored = expected.checksums.as_ref().and_then(|checksums| checksums.get(&type_name)).cloned().unwrap_or_default();
        if stored.is_empty() {
            return Err(InvalidPart { part_number: part.part_number, ..Default::default() }.into());
        }
        let supplied = Self::supplied_checksums(part);
        let got = supplied.get(&type_name).cloned().unwrap_or_default();
        // Full object completions may omit part checksums. Composite
        // completions may not. Any checksum that is supplied is still
        // validated, including one sent under the wrong algorithm.
        if supplied.values().all(String::is_empty) {
            if !self.checksum_type.full_object_requested() {
                return Err(missing_part_checksum(&type_name, part.part_number));
            }
        } else if got != stored {
            return Err(InvalidPart { part_number: part.part_number, exp_e_tag: stored, got_e_tag: got, ..Default::default() }.into());
        }
        let stored_checksum = match hash::new_checksum_string(&type_name, &stored) {
            Some(valid) if valid.valid() => valid,
            _ => return Err(InvalidPart { part_number: part.part_number, ..Default::default() }.into()),
        };
        if self.checksum_type.full_object_requested()
            && let Err(err) = self.checksum.add_part(stored_checksum.clone(), expected.actual_size)
        {
            return Err(InvalidPart { part_number: part.part_number, exp_e_tag: "<nil>".to_string(), got_e_tag: err.to_string(), ..Default::default() }.into());
        }
        self.combined.extend_from_slice(&stored_checksum.raw);
        Ok(())
    }

    /// The checksums the client sent for a part, by algorithm.
    fn supplied_checksums(part: &CompletePart) -> HashMap<String, String> {
        HashMap::from([
            (hash::CHECKSUM_CRC32.string(), part.checksum_crc32.clone()),
            (hash::CHECKSUM_CRC32_C.string(), part.checksum_crc32_c.clone()),
            (hash::CHECKSUM_SHA1.string(), part.checksum_sha1.clone()),
            (hash::CHECKSUM_SHA256.string(), part.checksum_sha256.clone()),
            (hash::CHECKSUM_CRC64_NVME.string(), part.checksum_crc64_nvme.clone()),
        ])
    }

    /// Compares the checksum the client wants with the one the parts add up to.
    fn verify_wanted(&self, options: &ObjectOptions, part_count: usize) -> Result<()> {
        let Some(wanted) = &options.want_checksum else {
            return Ok(());
        };
        if self.checksum_type.full_object_requested() {
            if wanted.encoded != self.checksum.encoded {
                return Err(complete_multipart_checksum_mismatch(&self.checksum_type.string()));
            }
        } else if wanted.matches(&self.combined, part_count as i64).is_err() {
            // `matches` answers a mismatch of the value or of the number of parts, and nothing else.
            return Err(complete_multipart_checksum_mismatch(&self.checksum_type.string()));
        }
        Ok(())
    }

    /// The checksum stored with the object, encrypted when the request asks for it; none for an upload without checksum.
    fn object_checksum(&mut self, options: &ObjectOptions) -> Option<Vec<u8>> {
        if !self.checksum_type.is_set() {
            return None;
        }
        self.checksum_type |= hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART;
        self.checksum.type_ = self.checksum_type;
        if !self.checksum_type.full_object_requested() {
            self.checksum = hash::new_checksum_from_data(self.checksum_type, &self.combined).unwrap_or_default();
        }
        let stored = self.checksum.append_to(Vec::new(), Some(&self.combined));
        Some(match &options.encrypt_fn {
            Some(encrypt_fn) => encrypt_fn("object-checksum", &stored),
            None => stored,
        })
    }
}

/// One completion of a multipart upload: checks the parts the client names against the stored ones, builds the metadata of the
/// final object and renames the upload to its final location.
pub struct CompleteUpload<'a> {
    set: &'a ErasureObjects,
    upload: UploadRef<'a>,
    parts: &'a [CompletePart],
    options: ObjectOptions,
}

impl<'a> CompleteUpload<'a> {
    async fn run(mut self) -> Result<ObjectInfo> {
        // `defer ns.Unlock(lkctx)` is emulated by the explicit unlock after the body.
        let held = self.hold_precondition_lock().await?;
        let completed = self.complete().await;
        if let Some((namespace_lock, lock_context)) = held {
            namespace_lock.unlock_exclusive(lock_context);
        }
        completed
    }

    /// A precondition or a replica lock reconcile needs the object lock for the whole completion.
    async fn hold_precondition_lock(&mut self) -> Result<Option<NamespaceLock>> {
        if (self.options.check_precond_fn.is_none() && !self.options.replica_lock_reconcile) || self.options.no_lock {
            return Ok(None);
        }
        let namespace_lock = self.set.new_ns_lock(self.upload.bucket, self.upload.object);
        let lock_context = namespace_lock.get_lock(&GLOBAL_CONTEXT, &self.set.deps.operation_timeout).await?;
        self.options.no_lock = true;
        Ok(Some((namespace_lock, lock_context)))
    }

    async fn complete(&mut self) -> Result<ObjectInfo> {
        self.set.check_write_precondition(self.upload.bucket, self.upload.object, &self.options).await?;
        let (mut file_info, parts_metadata) = self.set.existing_upload(self.upload, true).await?;
        self.reconcile_replica_lock(&mut file_info).await?;
        let mut stored = self.stored_upload(file_info, parts_metadata);

        let stored_parts = self.read_stored_parts(&stored).await?;
        let mut checksum = CompletionChecksum::start(self.upload.bucket, &stored.file_info, &self.options)?;
        let encryption = self.prepare_encryption(&stored.file_info, &checksum).await?;
        self.record_stored_parts(&mut stored.file_info, &stored_parts)?;

        // Order online disks and parts metadata in accordance with distribution order.
        let (online_disks, parts_metadata) = shuffle_disks_and_parts_metadata_by_index(&stored.online_disks, &stored.parts_metadata, &stored.file_info);
        stored.online_disks = online_disks;
        stored.parts_metadata = parts_metadata;

        // The parts the upload holds, for the cleanup of the files the request leaves out.
        let current = stored.file_info.clone();
        let (final_parts, totals) = self.validate_parts(&stored_parts, &mut checksum, &encryption)?;
        stored.file_info.parts = final_parts;
        checksum.verify_wanted(&self.options, self.parts.len())?;

        self.accept_replicated_checksum(&mut stored.file_info);
        if let Some(object_checksum) = checksum.object_checksum(&self.options) {
            stored.file_info.checksum = Some(object_checksum);
        }
        self.seal_metadata(&mut stored.file_info, &totals);
        self.share_metadata(&mut stored);

        let stale_paths = Self::part_paths_to_clean(&stored.upload_id_path, &current, &stored.file_info);
        self.commit(stored, &stale_paths).await
    }

    fn stored_upload(&self, file_info: FileInfo, parts_metadata: Vec<FileInfo>) -> StoredUpload {
        StoredUpload {
            upload_id_path: self.set.get_upload_id_dir(self.upload.bucket, self.upload.object, self.upload.upload_id),
            online_disks: self.set.get_disks(),
            write_quorum: file_info.write_quorum(self.set.default_w_quorum() as isize),
            read_quorum: file_info.read_quorum(self.set.default_r_quorum() as isize),
            file_info,
            parts_metadata,
        }
    }

    fn object_info_getter(&self) -> ObjectInfoGetFn {
        self.options.replica_object_info.clone().unwrap_or_else(|| er_get_object_info_fn(self.set))
    }

    /// Reconciles against the upload's persisted version, under the object lock.
    /// Multi-pool callers supply a resolver spanning all pools, including those
    /// draining their contents; the upload itself stays in its original pool.
    async fn reconcile_replica_lock(&self, file_info: &mut FileInfo) -> Result<()> {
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
    async fn read_stored_parts(&self, stored: &StoredUpload) -> Result<Vec<ObjectPartInfo>> {
        let part_dir = path_join(&[&stored.upload_id_path, &stored.file_info.data_dir]) + SLASH_SEPARATOR;
        let part_meta_paths: Vec<String> = self.parts.iter().map(|part| path_join(&[&part_dir, &format!("part.{}.meta", part.part_number)])).collect();
        let part_numbers: Vec<i32> = self.parts.iter().map(|part| part.part_number).collect();
        // One answer for each path, in the order of the paths.
        read_parts(&stored.online_disks, self.set.sys().multipart(), &part_meta_paths, &part_numbers, stored.read_quorum).await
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
    async fn prepare_encryption(&mut self, file_info: &FileInfo, checksum: &CompletionChecksum) -> Result<UploadEncryption> {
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
    async fn customer_object_key(&self, file_info: &FileInfo) -> Result<Vec<u8>> {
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
    fn record_stored_parts(&self, file_info: &mut FileInfo, stored_parts: &[ObjectPartInfo]) -> Result<()> {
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
    fn validate_parts(&self, stored_parts: &[ObjectPartInfo], checksum: &mut CompletionChecksum, encryption: &UploadEncryption) -> Result<(Vec<ObjectPartInfo>, PartTotals)> {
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
    fn validate_part(part: &CompletePart, expected: &ObjectPartInfo, is_last: bool, checksum: &mut CompletionChecksum, encryption: &UploadEncryption) -> Result<ObjectPartInfo> {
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
    fn accept_replicated_checksum(&mut self, file_info: &mut FileInfo) {
        let Some(encoded) = self.options.user_defined.remove(REPLICATION_SSEC_CHECKSUM_HEADER) else {
            return;
        };
        if let Ok(decoded) = StdEncoding.decode(&encoded) {
            file_info.checksum = Some(decoded);
        }
    }

    /// Removes the internal headers and records the size, modification time, ETag and actual size of the final object.
    fn seal_metadata(&self, file_info: &mut FileInfo, totals: &PartTotals) {
        // Remove superfluous internal headers.
        for header in [hash::SRV_MULTIPART_CHECKSUM, hash::SRV_MULTIPART_CHECKSUM_TYPE, MULTIPART_META_BUCKET, MULTIPART_META_OBJECT] {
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
    fn share_metadata(&self, stored: &mut StoredUpload) {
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
    fn part_paths_to_clean(upload_id_path: &str, current: &FileInfo, file_info: &FileInfo) -> Vec<String> {
        let mut paths: Vec<String> = Vec::with_capacity(current.parts.len());
        for stored_part in &current.parts {
            paths.push(path_join(&[upload_id_path, &current.data_dir, &format!("part.{}.meta", stored_part.number)]));

            if object_part_index(&file_info.parts, stored_part.number as i64) == -1 {
                // Delete the missing part files. e.g,
                // Request 1: NewMultipart
                // Request 2: PutObjectPart 1
                // Request 3: PutObjectPart 2
                // Request 4: CompleteMultipartUpload --part 2
                // N.B. 1st part is not present. This part should be removed from the storage.
                paths.push(path_join(&[upload_id_path, &current.data_dir, &format!("part.{}", stored_part.number)]));
            }
        }
        paths
    }

    /// Renames the upload to its final location under the object lock.
    async fn commit(&self, stored: StoredUpload, stale_paths: &[String]) -> Result<ObjectInfo> {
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
        let renamed = self.rename_into_place(stored, stale_paths).await;
        if renamed.is_ok() {
            self.set.delete_all(self.set.sys().multipart(), &upload_id_path).await;
        }
        if let Some((namespace_lock, lock_context)) = held {
            namespace_lock.unlock_exclusive(lock_context);
        }
        renamed
    }

    async fn rename_into_place(&self, mut stored: StoredUpload, stale_paths: &[String]) -> Result<ObjectInfo> {
        let UploadRef { bucket, object, upload_id } = self.upload;
        self.check_overwrite_allowed(&stored.file_info).await?;
        if let Err(err) = self.set.check_replica_content(&StagedReplica { bucket, object, stage_bucket: self.set.sys().multipart(), stage_object: &stored.upload_id_path, metadata: &stored.parts_metadata, disks: &stored.online_disks, options: &self.options }).await {
            return Err(to_object_err(err, &[bucket, object]));
        }
        self.set.cleanup_multipart_path(stale_paths).await; // cleanup all part.N.meta, and skipped part.N's before final rename().

        // Rename the multipart object to final location.
        let renamed = rename_data(&stored.online_disks, &RenameMove { src: StoragePath::new(self.set.sys().multipart(), &stored.upload_id_path), dst: StoragePath::new(bucket, object) }, &stored.parts_metadata, stored.write_quorum).await;
        let (online_disks, versions, old_data_dir) = renamed.map_err(|err| to_object_err(err, &[bucket, object, upload_id]))?;
        stored.online_disks = online_disks;

        if let Err(err) = self.set.commit_rename_data_dir(ObjectRef::new(bucket, object), &old_data_dir, &stored.online_disks, stored.write_quorum).await {
            return Err(to_object_err(err, &[bucket, object, upload_id]));
        }
        self.queue_partial_heal(&stored, &versions);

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
    fn queue_partial_heal(&self, stored: &StoredUpload, versions: &[u8]) {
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

    /// Refuses to replace a locked version, or an existing version of the same id.
    async fn check_overwrite_allowed(&self, file_info: &FileInfo) -> Result<()> {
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

    async fn check_version_absent(&self, file_info: &FileInfo) -> Result<()> {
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
