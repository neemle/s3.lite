use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::locking::RWLocker;
use anyhow::{Result, anyhow};
use crate::erasure_multipart::{
    ErasureObjectsErasureMultipart2, MULTIPART_META_BUCKET, MULTIPART_META_OBJECT,
    multipart_upload_info,
};
use s3lite_erasure::cmd::{
    OBJECT_OP_IGNORED_ERRS, S3LITE_ERASURE_UPGRADED, eval_disks, reduce_write_quorum_errs,
    shuffle_disks_and_parts_metadata, write_all_metadata,
};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_metacache::cmd::metacache_set::fallback;
use s3lite_objects::erasure::ErasureObjects;
use s3lite_objects::erasure_audit::audit_object_erasure_set;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ListUploadsArgs, ObjectLayer};
use s3lite_ports::ports::storage::{RenameMove, StorageAPI, StoragePath, VersionLoc};
use s3lite_service_core::cmd::{
    BucketMetadataRegistry, Type, check_list_multipart_args, clone_mss, namespace_lock,
    timestamp_is_zero,
};
use s3lite_service_core::cmd::hub_ports::SiteReplicationDiagnostics;
use s3lite_types::cmd::{
    FileInfo, HTTPRangeSpecMethods, ListMultipartsInfo, MultipartInfo, NewMultipartUploadResult,
    PreConditionFailed, is_err_object_not_found, is_err_version_not_found, new_file_info,
    to_object_err,
};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::reloc::erasure::multipart_upload_time;
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::misc::must_get_uuid;
use s3lite_types::reloc::replication::REPLICATION_SSEC_CHECKSUM_HEADER;
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_xl_storage::cmd::{MetaTarget, disk, mod_time, rename};
use std::collections::HashMap;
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
use crate::internal::config::storageclass;
use crate::internal::hash;
use crate::internal::http as xhttp;
use crate::pkg::mimedb;
use crate::pkg::sync::errgroup;
use base64::engine::general_purpose::{STANDARD as StdEncoding, URL_SAFE_NO_PAD as RawURLEncoding};
use s3lite_time::Timestamp;

pub type DiskList = Vec<Option<Arc<dyn StorageAPI>>>;

/// A part file and its metadata moving from the temporary location to its place under the upload.
pub struct PartRename<'a> {
    pub src_bucket: &'a str,
    pub src_entry: &'a str,
    pub dst_bucket: &'a str,
    pub dst_entry: &'a str,
    pub opts_meta: &'a [u8],
    pub write_quorum: isize,
    pub skip_parent: &'a str,
}

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureMultipart4 {
    // listMultipartUploadsExact preserves the hashed exact-object lookup used by
    // multipart write placement and nonempty public listing prefixes.
    async fn list_multipart_uploads_exact(&self, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo>;
    /// The disks to list uploads from: the local ones, else the non-healing ones.
    async fn disks_for_upload_listing(&self) -> DiskList;
    /// The upload IDs of an object as the first listable disk holds them; none when the object has no uploads.
    async fn list_upload_ids(&self, bucket: &str, object: &str) -> Result<Option<(Arc<dyn StorageAPI>, Vec<String>)>>;
    async fn upload_infos(&self, disk: &Arc<dyn StorageAPI>, bucket: &str, object: &str, upload_ids: Vec<String>) -> Result<Vec<MultipartInfo>>;
    /// Fills one page of the sorted uploads, starting after the upload ID marker.
    fn fill_uploads_page(result: &mut ListMultipartsInfo, uploads: &[MultipartInfo], upload_id_marker: &str);
    async fn list_multipart_uploads(&self, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo>;
    // newMultipartUpload - wrapper for initializing a new multipart
    // request; returns a unique upload id.
    //
    // Internally this function creates 'uploads.json' associated for the
    // incoming object at
    // '.minio.sys/multipart/bucket/object/uploads.json' on all the
    // disks. `uploads.json` carries metadata regarding on-going multipart
    // operation(s) on the object.
    async fn perform_new_multipart_upload(&self, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult>;
    async fn start_upload(&self, bucket: &str, object: &str, options: &ObjectOptions) -> Result<NewMultipartUploadResult>;
    /// A new upload ID, and the directory of the upload.
    fn new_upload_id(&self, bucket: &str, object: &str, mod_time: Timestamp) -> (String, String);
    /// The file info of a new upload with the given data and parity drive counts.
    fn new_upload_file_info(bucket: &str, object: &str, options: &ObjectOptions, drive_counts: (i32, i32), user_defined: &mut HashMap<String, String>) -> FileInfo;
    /// Fails an upload or a completion whose precondition does not hold.
    async fn check_write_precondition(&self, bucket: &str, object: &str, options: &ObjectOptions) -> Result<()>;
    /// The data and parity drive counts of a new upload, based on the storage class metadata. When the storage class is
    /// availability optimized, the parity is raised by the number of offline drives.
    fn upload_drive_counts(&self, bucket: &str, object: &str, online_disks: &[Option<Arc<dyn StorageAPI>>], user_defined: &mut HashMap<String, String>) -> Result<(i32, i32)>;
    /// The encrypted checksum a replication request carries, removed from the metadata.
    fn take_replicated_checksum(user_defined: &mut HashMap<String, String>) -> Option<Vec<u8>>;
    /// Adds the content type, drops the standard storage class and records the checksum algorithm of the upload.
    fn complete_upload_metadata(object: &str, options: &ObjectOptions, user_defined: &mut HashMap<String, String>);
    // NewMultipartUpload - initialize a new multipart upload, returns a
    // unique id. The unique id returned here is of UUID form, for each
    // subsequent request each UUID is unique.
    //
    // Implements S3 compatible initiate multipart API.
    async fn new_multipart_upload(&self, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult>;
    async fn rename_part_on_disk(disk: Option<Arc<dyn StorageAPI>>, mv: RenameMove, opts_meta: Vec<u8>, skip_parent: String) -> Result<()>;
    // renamePart - renames multipart part to its relevant location under uploadID.
    async fn rename_part(&self, disks: &[Option<Arc<dyn StorageAPI>>], rename: &PartRename<'_>) -> (DiskList, Result<()>);
}

impl ErasureObjectsErasureMultipart4 for ErasureObjects {
    // listMultipartUploadsExact preserves the hashed exact-object lookup used by
    // multipart write placement and nonempty public listing prefixes.
    async fn list_multipart_uploads_exact(&self, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        let ListUploadsArgs { bucket, prefix: object, key_marker, upload_id_marker, delimiter, max_uploads } = args;
        audit_object_erasure_set(&GLOBAL_CONTEXT, "ListMultipartUploads", object, self);

        let mut result = ListMultipartsInfo {
            max_uploads,
            key_marker: key_marker.to_string(),
            prefix: object.to_string(),
            delimiter: delimiter.to_string(),
            ..Default::default()
        };

        let Some((disk, upload_ids)) = self.list_upload_ids(bucket, object).await? else {
            return Ok(result);
        };

        // S3 spec says uploadIDs should be sorted based on initiated time, we need
        // to read the metadata entry.
        let mut uploads = self.upload_infos(&disk, bucket, object, upload_ids).await?;
        uploads.sort_by(|earlier, later| earlier.initiated.cmp(&later.initiated));
        Self::fill_uploads_page(&mut result, &uploads, upload_id_marker);
        Ok(result)
    }

    /// The disks to list uploads from: the local ones, else the non-healing ones.
    async fn disks_for_upload_listing(&self) -> DiskList {
        let local: DiskList = self.get_online_local_disks().await.into_iter().map(Some).collect();
        if !local.is_empty() {
            return local;
        }
        let (non_healing, ok) = self.get_online_disks_with_healing(false).await;
        if ok { non_healing } else { self.get_online_disks().await.into_iter().map(Some).collect() }
    }

    /// The upload IDs of an object as the first listable disk holds them; none when the object has no uploads.
    async fn list_upload_ids(&self, bucket: &str, object: &str) -> Result<Option<(Arc<dyn StorageAPI>, Vec<String>)>> {
        for disk in self.disks_for_upload_listing().await.into_iter().flatten().filter(|disk| disk.is_online()) {
            let upload_dir = StoragePath::new(self.sys().multipart().to_string(), self.get_multipart_sha_dir(bucket, object));
            match disk.list_dir(&GLOBAL_CONTEXT, bucket.to_string(), upload_dir, -1).await {
                Ok(entries) => {
                    let upload_ids = entries.iter().map(|entry| entry.trim_end_matches(SLASH_SEPARATOR).to_string()).collect();
                    return Ok(Some((disk, upload_ids)));
                }
                Err(error) if s3lite_errkit::has(&error, &StorageError::DiskNotFound) => continue,
                Err(error) if s3lite_errkit::has(&error, &StorageError::FileNotFound) => return Ok(None),
                Err(error) => return Err(to_object_err(error, &[bucket, object])),
            }
        }
        Ok(None)
    }

    async fn upload_infos(&self, disk: &Arc<dyn StorageAPI>, bucket: &str, object: &str, upload_ids: Vec<String>) -> Result<Vec<MultipartInfo>> {
        let mut uploads: Vec<MultipartInfo> = Vec::new();
        let mut populated = std::collections::HashSet::new();
        for upload_id in upload_ids {
            if !populated.insert(upload_id.clone()) {
                continue;
            }
            let mut fallback = Timestamp::default();
            if multipart_upload_time(&upload_id).is_none() {
                let location = VersionLoc {
                    origvolume: bucket.to_string(),
                    path: StoragePath::new(self.sys().multipart().to_string(), path_join(&[&self.get_multipart_sha_dir(bucket, object), &upload_id])),
                    version_id: String::new(),
                };
                fallback = disk.read_version(&GLOBAL_CONTEXT, location, ReadOptions::default()).await.map_err(|error| to_object_err(error, &[bucket, object]))?.mod_time;
            }
            uploads.push(multipart_upload_info(&self.deps.node.deployment_id(), bucket, object, &upload_id, fallback));
        }
        Ok(uploads)
    }

    /// Fills one page of the sorted uploads, starting after the upload ID marker.
    fn fill_uploads_page(result: &mut ListMultipartsInfo, uploads: &[MultipartInfo], upload_id_marker: &str) {
        let mut upload_index = 0usize;
        if !upload_id_marker.is_empty() {
            upload_index = uploads.iter().position(|upload| upload.upload_id == upload_id_marker).map_or(uploads.len(), |position| position + 1);
        }
        while upload_index < uploads.len() {
            result.uploads.push(uploads[upload_index].clone());
            result.next_upload_id_marker = uploads[upload_index].upload_id.clone();
            upload_index += 1;
            if result.uploads.len() as i32 == result.max_uploads {
                break;
            }
        }

        result.is_truncated = upload_index < uploads.len();

        if !result.is_truncated {
            result.next_key_marker = String::new();
            result.next_upload_id_marker = String::new();
        }
    }

    async fn list_multipart_uploads(&self, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        check_list_multipart_args(self.sys(), args.bucket, args.prefix, args.key_marker, args.upload_id_marker)?;
        self.list_multipart_uploads_exact(args).await
    }

    // newMultipartUpload - wrapper for initializing a new multipart
    // request; returns a unique upload id.
    //
    // Internally this function creates 'uploads.json' associated for the
    // incoming object at
    // '.minio.sys/multipart/bucket/object/uploads.json' on all the
    // disks. `uploads.json` carries metadata regarding on-going multipart
    // operation(s) on the object.
    async fn perform_new_multipart_upload(&self, bucket: &str, object: &str, mut options: ObjectOptions) -> Result<NewMultipartUploadResult> {
        // `defer ns.Unlock(lkctx)` is emulated by the explicit unlock after the body.
        let mut held: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        if options.check_precond_fn.is_some() && !options.no_lock {
            let namespace_lock = self.new_ns_lock(bucket, object);
            let lock_context = namespace_lock.get_lock(&GLOBAL_CONTEXT, &self.deps.operation_timeout).await?;
            held = Some((namespace_lock, lock_context));
            options.no_lock = true;
        }
        let started = self.start_upload(bucket, object, &options).await;
        if let Some((namespace_lock, lock_context)) = held {
            namespace_lock.unlock_exclusive(lock_context);
        }
        started
    }

    async fn start_upload(&self, bucket: &str, object: &str, options: &ObjectOptions) -> Result<NewMultipartUploadResult> {
        self.check_write_precondition(bucket, object, options).await?;

        let mut user_defined = clone_mss(&options.user_defined);
        user_defined.insert(MULTIPART_META_BUCKET.to_string(), bucket.to_string());
        user_defined.insert(MULTIPART_META_OBJECT.to_string(), object.to_string());
        if !options.preserve_e_tag.is_empty() {
            user_defined.insert("etag".to_string(), options.preserve_e_tag.clone());
        }
        let online_disks = self.get_disks();
        let drive_counts = self.upload_drive_counts(bucket, object, &online_disks, &mut user_defined)?;
        let file_info = Self::new_upload_file_info(bucket, object, options, drive_counts, &mut user_defined);
        Self::complete_upload_metadata(object, options, &mut user_defined);

        // Initialize erasure metadata.
        let (online_disks, mut parts_metadata) = shuffle_disks_and_parts_metadata(&online_disks, &vec![file_info.clone(); online_disks.len()], &file_info);

        // Fill all the necessary metadata.
        // Update `xl.meta` content on each disks.
        let mod_time = if timestamp_is_zero(&options.m_time) { self.deps.clock.now() } else { options.m_time };
        for metadata in &mut parts_metadata {
            (metadata.fresh, metadata.mod_time, metadata.metadata) = (true, mod_time, user_defined.clone());
        }
        let (upload_id, upload_id_path) = self.new_upload_id(bucket, object, mod_time);

        // Write updated `xl.meta` to all disks. We now know the number of blocks this object needs for data and parity,
        // which establishes the write quorum.
        let (data_drives, parity_drives) = drive_counts;
        let write_quorum = if data_drives == parity_drives { data_drives + 1 } else { data_drives };
        if let (_, Some(err)) = write_all_metadata(&GLOBAL_CONTEXT, &online_disks, MetaTarget { origbucket: bucket, bucket: self.sys().multipart(), prefix: &upload_id_path, quorum: write_quorum as i64 }, &parts_metadata).await {
            return Err(to_object_err(err, &[bucket, object]));
        }

        Ok(NewMultipartUploadResult {
            upload_id,
            checksum_algo: user_defined.get(hash::SRV_MULTIPART_CHECKSUM).cloned().unwrap_or_default(),
            checksum_type: user_defined.get(hash::SRV_MULTIPART_CHECKSUM_TYPE).cloned().unwrap_or_default(),
            ..Default::default()
        })
    }

    /// A new upload ID, and the directory of the upload.
    fn new_upload_id(&self, bucket: &str, object: &str, mod_time: Timestamp) -> (String, String) {
        let upload_uuid = format!("{}x{}", must_get_uuid(), mod_time.timestamp_nanos_opt().unwrap_or_default());
        let upload_id = RawURLEncoding.encode(format!("{}.{}", self.deps.node.deployment_id(), upload_uuid).as_bytes());
        (upload_id, self.get_upload_id_dir(bucket, object, &upload_uuid))
    }

    /// The file info of a new upload with the given data and parity drive counts.
    fn new_upload_file_info(bucket: &str, object: &str, options: &ObjectOptions, drive_counts: (i32, i32), user_defined: &mut HashMap<String, String>) -> FileInfo {
        let mut file_info = new_file_info(&path_join(&[bucket, object]), drive_counts.0 as isize, drive_counts.1 as isize);
        file_info.version_id = options.version_id.clone();
        if options.versioned && file_info.version_id.is_empty() {
            file_info.version_id = must_get_uuid();
        }
        file_info.data_dir = must_get_uuid();
        if let Some(checksum) = Self::take_replicated_checksum(user_defined) {
            file_info.checksum = Some(checksum);
        }
        file_info
    }

    /// Fails an upload or a completion whose precondition does not hold.
    async fn check_write_precondition(&self, bucket: &str, object: &str, options: &ObjectOptions) -> Result<()> {
        let Some(check) = &options.check_precond_fn else {
            return Ok(());
        };
        match self.read_object_info(bucket, object, options).await {
            Ok(info) if check(info.clone()).await => Err(PreConditionFailed {}.into()),
            Ok(_) => Ok(()),
            Err(err) if !is_err_version_not_found(&err) && !is_err_object_not_found(&err) => Err(err),
            // if object doesn't exist return error for If-Match conditional requests
            // If-None-Match should be allowed to proceed for non-existent objects
            Err(err) if options.has_if_match => Err(err),
            Err(_) => Ok(()),
        }
    }

    /// The data and parity drive counts of a new upload, based on the storage class metadata. When the storage class is
    /// availability optimized, the parity is raised by the number of offline drives.
    fn upload_drive_counts(&self, bucket: &str, object: &str, online_disks: &[Option<Arc<dyn StorageAPI>>], user_defined: &mut HashMap<String, String>) -> Result<(i32, i32)> {
        let storage_class = self.deps.storage_class.snapshot();
        let mut parity_drives = storage_class.get_parity_for_sc(&user_defined.get(xhttp::AMZ_STORAGE_CLASS).cloned().unwrap_or_default());
        if parity_drives < 0 {
            parity_drives = self.default_parity_count as i32;
        }

        let drive_count = online_disks.len() as i32;
        if storage_class.availability_optimized() {
            // If we have offline disks upgrade the number of erasure codes for this object.
            let parity_orig = parity_drives;
            let offline_drives = online_disks.iter().filter(|disk| !disk.as_ref().is_some_and(|disk| disk.is_online())).count() as i32;
            parity_drives += offline_drives;

            if offline_drives >= (drive_count + 1) / 2 {
                // if offline drives are more than 50% of the drives
                // we have no quorum, we shouldn't proceed just
                // fail at that point.
                return Err(to_object_err(anyhow::Error::new(ErasureError::WriteQuorum), &[bucket, object]));
            }

            parity_drives = parity_drives.min(drive_count / 2);

            if parity_orig != parity_drives {
                user_defined.insert(S3LITE_ERASURE_UPGRADED.to_string(), format!("{parity_orig}->{parity_drives}"));
            }
        }
        Ok((drive_count - parity_drives, parity_drives))
    }

    /// The encrypted checksum a replication request carries, removed from the metadata.
    fn take_replicated_checksum(user_defined: &mut HashMap<String, String>) -> Option<Vec<u8>> {
        let encoded = user_defined.get(REPLICATION_SSEC_CHECKSUM_HEADER).cloned().unwrap_or_default();
        if encoded.is_empty() {
            return None;
        }
        user_defined.remove(REPLICATION_SSEC_CHECKSUM_HEADER);
        StdEncoding.decode(&encoded).ok()
    }

    /// Adds the content type, drops the standard storage class and records the checksum algorithm of the upload.
    fn complete_upload_metadata(object: &str, options: &ObjectOptions, user_defined: &mut HashMap<String, String>) {
        // Guess content-type from the extension if possible.
        if user_defined.get("content-type").cloned().unwrap_or_default().is_empty() {
            user_defined.insert("content-type".to_string(), mimedb::type_by_extension(crate::domain::kernel::pathx::ext(object)));
        }

        // if storageClass is standard no need to save it as part of metadata.
        if user_defined.get(xhttp::AMZ_STORAGE_CLASS).cloned().unwrap_or_default() == storageclass::STANDARD {
            user_defined.remove(xhttp::AMZ_STORAGE_CLASS);
        }

        if let Some(wanted) = &options.want_checksum
            && wanted.type_.is_set()
        {
            user_defined.insert(hash::SRV_MULTIPART_CHECKSUM.to_string(), wanted.type_.string());
            user_defined.insert(hash::SRV_MULTIPART_CHECKSUM_TYPE.to_string(), wanted.type_.obj_type());
        }
    }

    // NewMultipartUpload - initialize a new multipart upload, returns a
    // unique id. The unique id returned here is of UUID form, for each
    // subsequent request each UUID is unique.
    //
    // Implements S3 compatible initiate multipart API.
    async fn new_multipart_upload(&self, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult> {
        if !options.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "NewMultipartUpload", object, self);
        }

        self.perform_new_multipart_upload(bucket, object, options).await
    }

    async fn rename_part_on_disk(disk: Option<Arc<dyn StorageAPI>>, mv: RenameMove, opts_meta: Vec<u8>, skip_parent: String) -> Result<()> {
        let Some(disk) = disk else {
            return Err(anyhow::Error::new(StorageError::DiskNotFound));
        };
        disk.rename_part(&GLOBAL_CONTEXT, mv, opts_meta, skip_parent).await
    }

    // renamePart - renames multipart part to its relevant location under uploadID.
    async fn rename_part(&self, disks: &[Option<Arc<dyn StorageAPI>>], rename: &PartRename<'_>) -> (DiskList, Result<()>) {
        let paths: Vec<String> = vec![rename.dst_entry.to_string(), format!("{}.meta", rename.dst_entry)];

        // cleanup existing paths first across all drives.
        self.cleanup_multipart_path(&paths).await;

        let group = errgroup::with_n_errs(disks.len());

        // Rename file on all underlying storage disks.
        for (index, disk) in disks.iter().enumerate() {
            let mv = RenameMove { src: StoragePath::new(rename.src_bucket.to_string(), rename.src_entry.to_string()), dst: StoragePath::new(rename.dst_bucket.to_string(), rename.dst_entry.to_string()) };
            group.go(Self::rename_part_on_disk(disk.clone(), mv, rename.opts_meta.to_vec(), rename.skip_parent.to_string()), index);
        }

        // Wait for all renames to finish.
        let mut errs = group.wait().await;

        let err = reduce_write_quorum_errs(&GLOBAL_CONTEXT, &mut errs, &OBJECT_OP_IGNORED_ERRS, rename.write_quorum as i64);
        if err.is_some() {
            self.cleanup_multipart_path(&paths).await;
        }

        // We can safely allow RenameFile errors up to len(er.getDisks()) - writeQuorum
        // otherwise return failure. Cleanup successful renames.
        (eval_disks(disks, &errs), err.map_or(Ok(()), Err))
    }
}
