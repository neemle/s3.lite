use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::audit_object_erasure_set;
use crate::is_object_dangling;
use crate::prelude::Arc;
use crate::prelude::HashMap;
use s3lite_ports::ports::locking::RWLocker;
use crate::pkg::sync::errgroup;
use crate::erasure_object::info_version::{audit_dangling_object_deletion, delete_marker_error, g14_ignored_targets, is_plain_not_found, join_errs, listing_read_quorum_error, missing_version_error, pick_latest_quorum_files_info, read_all_raw_file_info, should_check_for_dangling};
use crate::erasure_object::metadata_copy::MetadataCopy;
use crate::erasure_object::read_lock_hold::ReadLockHold;
use crate::erasure_object::object_read_session::ObjectReadSession;
use crate::erasure_object::read_window::ReadWindow;
use crate::erasure_object::object_snapshot::ObjectSnapshot;
use crate::erasure_object::object_decoder::ObjectDecoder;
use crate::erasure_object::dangling_evidence::DanglingEvidence;
use crate::erasure_object::file_info_lookup::FileInfoLookup;

impl ErasureObjects {
// CopyObject - copy object source object to destination object.
    // if source object and destination object are same we only
    // update metadata.
    pub async fn copy_object(&self, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        if !spec.dst_opts.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "CopyObject", spec.dst_object, self);
        }

        // This call shouldn't be used for anything other than metadata updates or adding self referential versions.
        if !spec.src_info.metadata_only {
            return Err(NotImplemented::default().into());
        }

        let mut held: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        if !spec.dst_opts.no_lock {
            let lock = self.new_ns_lock(spec.dst_bucket, spec.dst_object);
            let lock_context = lock.get_lock(&GLOBAL_CONTEXT, &self.deps.operation_timeout).await?;
            held = Some((lock, lock_context));
        }
        let result = MetadataCopy { objects: self, spec }.run().await;
        if let Some((lock, lock_context)) = held {
            lock.unlock_exclusive(lock_context);
        }
        result
    }

// GetObjectNInfo - returns object info and an object
    // Read(Closer). When err != nil, the returned reader is always nil.
    // TODO(port): Go sometimes returns a non-nil *GetObjectReader (with ObjInfo only) together with an error.
    pub async fn get_object_n_info(&self, object: ObjectRef<'_>, range: Option<&HTTPRangeSpec>, headers: &::http::HeaderMap, options: ObjectOptions) -> Result<GetObjectReader> {
        if !options.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "GetObject", object.object, self);
        }
        let lock = ReadLockHold::acquire(self, object, &options).await?;
        let mut session = ObjectReadSession { objects: self, object, range, headers, options, lock };
        let result = session.open().await;
        session.lock.release();
        result
    }
}

impl ErasureObjects {
// The erasure coder of an object, fed from the shared shard buffer pool.
    pub fn pooled_erasure(&self, file_info: &FileInfo) -> Result<Erasure> {
        let layout = &file_info.erasure;
        new_erasure(&GLOBAL_CONTEXT, layout.data_blocks, layout.parity_blocks, layout.block_size).map(|erasure| erasure.with_pool(self.deps.byte_pool.clone()))
    }

pub async fn get_object_with_file_info(&self, object: ObjectRef<'_>, window: ReadWindow, writer: &mut (dyn tokio::io::AsyncWrite + Send + Unpin), snapshot: ObjectSnapshot<'_>) -> Result<()> {
        let file_info = snapshot.file_info;
        let window = window.resolve(file_info)?;
        // Get start part index and offset, and the last part index to read given length.
        let first = window.part_at(file_info, window.start_offset)?;
        let (last_part_index, _) = window.part_at(file_info, window.end_offset())?;
        ObjectDecoder::new(self, object, snapshot)?.decode(first, last_part_index, window.length, writer).await
    }

// GetObjectInfo - reads object metadata and replies back ObjectInfo.
    pub async fn get_object_info(&self, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        let (obj_info, error) = self.get_object_info_full(bucket, object, options).await;
        match error {
            Some(error) => Err(with_object_info(obj_info, error)), // Go returns (objInfo, err)
            None => Ok(obj_info),
        }
    }

// GetObjectInfoFull - like Go's GetObjectInfo, returns the ObjectInfo together with the error.
    pub async fn get_object_info_full(&self, bucket: &str, object: &str, options: ObjectOptions) -> (ObjectInfo, Option<Error>) {
        if !options.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "GetObjectInfo", object, self);
        }

        let mut held: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        if !options.no_lock {
            // Lock the object before reading.
            let lock = self.new_ns_lock(bucket, object);
            match lock.get_r_lock(&GLOBAL_CONTEXT, &self.deps.operation_timeout).await {
                Ok(lock_context) => held = Some((lock, lock_context)),
                Err(error) => return (ObjectInfo::default(), Some(error)),
            }
        }

        let result = self.read_object_info_with_error(bucket, object, &options).await;
        if let Some((lock, lock_context)) = held {
            lock.r_unlock(lock_context);
        }
        result
    }
}

impl ErasureObjects {
// Replaces a read failure by not found when the object is dangling and could be deleted.
    pub async fn resolve_dangling(&self, error: Error, object: ObjectRef<'_>, evidence: DanglingEvidence<'_>, options: &ObjectOptions) -> Error {
        if !should_check_for_dangling(&error, evidence.errs, object.bucket, self.sys()) {
            return error;
        }
        match self.delete_if_dangling(object.bucket, object.object, evidence, options).await {
            Ok(_) => missing_version_error(&options.version_id),
            Err(_) => error,
        }
    }

pub async fn delete_if_dangling(&self, bucket: &str, object: &str, evidence: DanglingEvidence<'_>, options: &ObjectOptions) -> Result<FileInfo> {
        // Restore and restored-copy cleanup must preserve the version on read
        // failure, including lookups and failure cleanup that reread metadata.
        if options.transition.expire_restored || options.transition.restore_request.is_some() {
            return Err(anyhow::Error::new(ErasureError::ReadQuorum));
        }
        let data_errs: HashMap<usize, Vec<i32>> = evidence.data_errs_by_part.map_or_default(|parts| parts.iter().map(|(part, codes)| (*part as usize, codes.clone())).collect());
        let (meta, ok) = is_object_dangling(evidence.meta_arr, evidence.errs, &data_errs);
        if !ok {
            // We only come here if we cannot figure out if the object
            // can be deleted safely, in such a scenario return ReadQuorum error.
            return Err(anyhow::Error::new(ErasureError::ReadQuorum));
        }
        let mut tags = self.dangling_tags(&meta, &evidence);
        let file_info = FileInfo { version_id: if options.version_id.is_empty() { meta.version_id.clone() } else { options.version_id.clone() }, ..Default::default() };
        for (index, error) in self.delete_version_on_all_disks(bucket, object, file_info).await.iter().enumerate() {
            tags.insert(format!("ddisk-{index}"), error.as_ref().map_or_else(|| "<nil>".to_string(), ToString::to_string));
        }
        audit_dangling_object_deletion(self.deps.host, bucket, object, &meta.version_id, &tags);
        Ok(meta)
    }

// The audit tags that describe a dangling object.
    pub(super) fn dangling_tags(&self, meta: &FileInfo, evidence: &DanglingEvidence<'_>) -> HashMap<String, String> {
        let mut tags: HashMap<String, String> = HashMap::with_capacity(16);
        tags.insert("set".to_string(), self.set_index.to_string());
        tags.insert("pool".to_string(), self.pool_index.to_string());
        tags.insert("merrs".to_string(), join_errs(evidence.errs));
        tags.insert("derrs".to_string(), format!("{:?}", evidence.data_errs_by_part));
        if meta.is_valid() {
            tags.insert("sz".to_string(), meta.size.to_string());
            tags.insert("mt".to_string(), meta.mod_time.to_iso8601_basic());
            tags.insert("d:p".to_string(), format!("{}:{}", meta.erasure.data_blocks, meta.erasure.parity_blocks));
        } else {
            tags.insert("invalid".to_string(), "1".to_string());
            tags.insert("d:p".to_string(), format!("{}:{}", self.set_drive_count - self.default_parity_count, self.default_parity_count));
        }
        let offline = evidence.offline_disks();
        if offline > 0 {
            tags.insert("offline".to_string(), offline.to_string());
        }
        tags
    }

// Deletes the version from every disk, with a fresh tier free version id; returns the error of each disk.
    pub(super) async fn delete_version_on_all_disks(&self, bucket: &str, object: &str, mut file_info: FileInfo) -> Vec<Option<Error>> {
        file_info.set_tier_free_version_id(&must_get_uuid());
        let disks = self.get_disks();
        let group = errgroup::with_n_errs(disks.len());
        for (index, disk) in disks.into_iter().enumerate() {
            let (bucket, object, file_info) = (bucket.to_string(), object.to_string(), file_info.clone());
            group.spawn(async move {
                let disk = disk.ok_or_else(|| anyhow::Error::new(StorageError::DiskNotFound))?;
                disk.delete_version(&GLOBAL_CONTEXT, StoragePath::new(bucket, object), file_info, DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await
            }, index);
        }
        group.wait().await
    }
}

impl ErasureObjects {
// The read quorum of the object, when the errors of the disks allow a read at all.
    pub(super) fn listing_read_quorum(&self, metadata: &Vec<FileInfo>, errs: &mut Vec<Option<Error>>) -> Option<i64> {
        let (quorum, _) = object_quorum_from_meta(&GLOBAL_CONTEXT, metadata, errs, self.default_parity_count as i64).ok()?;
        reduce_read_quorum_errs(&GLOBAL_CONTEXT, errs, &g14_ignored_targets(), quorum).is_none().then_some(quorum)
    }

// readListingFileInfo is the read-only, latest-version metadata path for listing
    // recovery. Ordinary GET keeps its fast-read, healing and dangling semantics.
    // Absence is proved before decoding can replace a native storage error: every
    // configured slot must have returned FileNotFound in this read.
    pub async fn read_listing_file_info(&self, bucket: &str, object: &str) -> Result<(FileInfo, bool)> {
        let quorum_error = || listing_read_quorum_error(bucket, object);
        let disks = self.get_disks();
        if disks.is_empty() || disks.len() != self.set_drive_count {
            return Err(quorum_error());
        }
        // An offline slot is not evidence of absence, even if a test or transport
        // implementation could return a cached not-found response for it.
        let online: Vec<Option<Arc<dyn StorageAPI>>> = disks.iter().map(|disk| disk.clone().filter(|disk| disk.is_online())).collect();
        let (raw, mut errs) = read_all_raw_file_info(&online, bucket, object, false).await;
        // TODO(port): ctx.Err() check dropped (no context)
        if errs.iter().all(is_plain_not_found) {
            return Ok((FileInfo::default(), true));
        }

        // Keep the same latest-version and actual object parity quorum as GET,
        // without its opportunistic dangling deletion or generic NotFound mapping.
        let metadata = pick_latest_quorum_files_info(&raw, &mut errs, ObjectRef::new(bucket, object), false, false);
        let quorum = self.listing_read_quorum(&metadata, &mut errs).ok_or_else(quorum_error)?;
        let (_, mod_time, etag) = list_online_disks(&disks, &metadata, &errs, quorum);
        let file_info = pick_valid_file_info(&GLOBAL_CONTEXT, &metadata, mod_time, &etag, quorum).map_err(|_| quorum_error())?;
        if !file_info.deleted && file_info.erasure.distribution.len() != disks.len() {
            return Err(quorum_error());
        }
        Ok((file_info, false))
    }
}

impl ErasureObjects {
pub async fn get_object_file_info(&self, bucket: &str, object: &str, options: &ObjectOptions, read_data: bool) -> Result<(FileInfo, Vec<FileInfo>, Vec<Option<Arc<dyn StorageAPI>>>)> {
        let lookup = Arc::new(FileInfoLookup::new(self, ObjectRef::new(bucket, object), options, read_data));
        let (mut done_rx, mrf_check_tx) = lookup.spawn_reads();
        let outcome = lookup.wait_for_quorum(&mut done_rx).await;
        if let Some(error) = outcome.error {
            return Err(lookup.read_failure(error, outcome.total_resp, options).await);
        }
        let mut quorum = outcome.quorum;
        lookup.check_distribution(&quorum)?;
        quorum.discard_inconsistent();

        // select { case mrfCheck <- fi.ShallowCopy(): case <-ctx.Done(): }
        let _ = mrf_check_tx.send(quorum.file_info.shallow_copy()).await;

        Ok((quorum.file_info, quorum.online_meta, quorum.online_disks))
    }

// getObjectInfo - wrapper for reading object metadata and constructs ObjectInfo.
    // Go returns objInfo together with some errors (delete marker); use getObjectInfoFull for that.
    pub async fn read_object_info(&self, bucket: &str, object: &str, options: &ObjectOptions) -> Result<ObjectInfo> {
        let (obj_info, error) = self.read_object_info_with_error(bucket, object, options).await;
        error.map_or(Ok(obj_info), Err)
    }

// getObjectInfoFull - same as Go getObjectInfo: ObjectInfo is returned together with the error
    // (a delete marker yields its ObjectInfo with StorageError::FileNotFound / RequestError::MethodNotAllowed).
    pub async fn read_object_info_with_error(&self, bucket: &str, object: &str, options: &ObjectOptions) -> (ObjectInfo, Option<Error>) {
        let (file_info, _, _) = match self.get_object_file_info(bucket, object, options, false).await {
            Ok(snapshot) => snapshot,
            Err(error) => return (ObjectInfo::default(), Some(to_object_err(error, &[bucket, object]))),
        };
        let obj_info = file_info.to_object_info(&HostDecrypter(self.deps.host), bucket, object, options.versioned || options.version_suspended);
        if file_info.deleted {
            // Make sure to return object info to provide extra information.
            let error = delete_marker_error(bucket, object, options.version_id.is_empty() || options.delete_marker);
            return (obj_info, Some(error));
        }

        (obj_info, None)
    }

// getObjectInfoAndQuorum - wrapper for reading object metadata and constructs ObjectInfo, additionally returns write quorum for the object.
    pub async fn get_object_info_and_quorum(&self, bucket: &str, object: &str, options: &ObjectOptions) -> (ObjectInfo, isize, Option<Error>) {
        let (file_info, _, _) = match self.get_object_file_info(bucket, object, options, false).await {
            Ok(snapshot) => snapshot,
            Err(error) => return (ObjectInfo::default(), self.default_w_quorum() as isize, Some(to_object_err(error, &[bucket, object]))),
        };

        let write_quorum = file_info.write_quorum(self.default_w_quorum() as isize);

        let obj_info = file_info.to_object_info(&HostDecrypter(self.deps.host), bucket, object, options.versioned || options.version_suspended);
        if !file_info.version_purge_status().empty() && !options.version_id.is_empty() {
            // Make sure to return object info to provide extra information.
            return (obj_info, write_quorum, Some(to_object_err(anyhow::Error::new(RequestError::MethodNotAllowed), &[bucket, object])));
        }

        if file_info.deleted {
            let error = delete_marker_error(bucket, object, options.version_id.is_empty() || options.delete_marker);
            return (obj_info, write_quorum, Some(error));
        }

        (obj_info, write_quorum, None)
    }
}
