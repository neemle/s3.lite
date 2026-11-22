//! Items lowered out of `cmd/erasure_sets/part_03_list_deleted_buckets` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::object::CopySpec;
use s3lite_ports::ports::object::ListUploadsArgs;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_ports::ports::object::PartRef;
use s3lite_ports::ports::object::PartsPage;
use s3lite_ports::ports::object::UploadRef;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::storage::StoragePath;
use std::sync::Arc;
use crate::cmd::BUCKET_METADATA_OP_IGNORED_ERRS;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::cmd::CompletePart;
use crate::cmd::DELETED_BUCKETS_PREFIX;
use s3lite_types::reloc::usage::DeletedObject;
use s3lite_types::cmd::Endpoints;
use crate::cmd::ErasureSets;
use anyhow::Error;
use s3lite_erasure::cmd::FormatErasureV3;
use s3lite_types::reloc::readers::GetObjectReader;
use s3lite_types::cmd::HTTPRangeSpec;
use std::collections::HashMap;
use s3lite_types::cmd::ListMultipartsInfo;
use s3lite_types::cmd::ListPartsInfo;
use crate::cmd::MAX_UPLOADS_LIST;
use s3lite_types::cmd::MultipartInfo;
use s3lite_types::cmd::NewMultipartUploadResult;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::reloc::usage::ObjectToDelete;
use s3lite_types::cmd::PartInfo;
use s3lite_types::reloc::readers::PutObjReader;
use s3lite_types::domain::types::RequestError;
use anyhow::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_types::cmd::StorageError;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::cmd::VolInfo;
use crate::cmd::err_delete_all_unsupported;
use s3lite_erasure::cmd::reduce_read_quorum_errs;
use s3lite_ctx::Ctx;
use s3lite_admin_types as admin_types;

// listDeletedBuckets lists deleted buckets from all disks.
pub async fn list_deleted_buckets(ctx: &Ctx, storage_disks: &[Option<Arc<dyn StorageAPI>>], del_buckets: &dashmap::DashMap<String, VolInfo>, read_quorum: usize, sys_dirs: &SysDirs) -> Result<()> {
    // TODO(port): errgroup.WithNErrs + g.Go emulated with join_all
    let futs = (0..storage_disks.len()).map(|index| async move {
        let Some(disk) = &storage_disks[index] else {
            // we ignore disk not found errors
            return None;
        };
        let vols_info = match disk.list_dir(ctx, "".to_string(), StoragePath::new(sys_dirs.meta().to_string(), (path_join(&[BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX])).to_string()), -1).await {
            Ok(names) => names,
            Err(err) => {
                if s3lite_errkit::has(&err, &StorageError::FileNotFound) {
                    return None;
                }
                return Some(err);
            }
        };
        for vol_name in &vols_info {
            if let Ok(mut vi) = disk.stat_vol(ctx, (path_join(&[sys_dirs.meta(), BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX, vol_name])).to_string()).await {
                vi.name = vol_name.strip_suffix(SLASH_SEPARATOR).unwrap_or(vol_name).to_string();
                del_buckets.insert(vol_name.clone(), vi);
            }
        }
        None
    });
    let mut errs: Vec<Option<Error>> = futures::future::join_all(futs).await;
    match reduce_read_quorum_errs(ctx, &mut errs, &s3lite_errkit::as_matchers(&BUCKET_METADATA_OP_IGNORED_ERRS[..]), read_quorum as i64) {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

impl ErasureSets {
    // GetObjectNInfo - returns object info and locked object ReadCloser
    pub async fn get_object_n_info(&self, object: ObjectRef<'_>, rs: Option<&HTTPRangeSpec>, headers: &::http::HeaderMap, options: ObjectOptions) -> Result<GetObjectReader> {
        let set = self.get_hashed_set(object.object);
        set.get_object_n_info(object, rs, headers, options).await
    }

    // PutObject - writes an object to hashedSet based on the object name.
    pub async fn put_object(&self, object: ObjectRef<'_>, data: &mut PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        let set = self.get_hashed_set(object.object);
        set.put_object(object.bucket, object.object, data, options).await
    }

    // GetObjectInfo - reads object metadata from the hashedSet based on the object name.
    pub async fn get_object_info(&self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        let set = self.get_hashed_set(object);
        set.get_object_info(bucket, object, options).await
    }

    // GetObjectInfoFull - GetObjectInfo that returns the ObjectInfo together with the error, like Go.
    pub async fn get_object_info_full(&self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> (ObjectInfo, Option<Error>) {
        let set = self.get_hashed_set(object);
        set.get_object_info_full(bucket, object, options).await
    }

    pub async fn delete_prefix(&self, _ctx: &Ctx, bucket: &str, prefix: &str) -> Result<()> {
        let futs = self.sets.iter().map(|set| async move {
            // This is a force delete, no reason to throw errors.
            let _ = set.delete_object(bucket, prefix, ObjectOptions { delete_prefix: true, ..Default::default() }).await;
        });
        futures::future::join_all(futs).await;
        Ok(())
    }

    // DeleteObject - deletes an object from the hashedSet based on the object name.
    pub async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if options.delete_all_versions {
            return Err(err_delete_all_unsupported());
        }
        if options.delete_prefix && !options.delete_prefix_object {
            self.delete_prefix(ctx, bucket, object).await?;
            return Ok(ObjectInfo::default());
        }
        let set = self.get_hashed_set(object);
        set.delete_object(bucket, object, options).await
    }

    // DeleteObjects - bulk delete of objects
    // Bulk delete is only possible within one set. For that purpose
    // objects are group by set first, and then bulk delete is invoked
    // for each set, the error response of each delete will be returned
    pub async fn delete_objects(&self, _ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        let groups = self.positions_by_set(&objects);

        // Invoke bulk delete on objects per set and save
        // the result of the delete operation
        let results = futures::future::join_all(groups.iter().map(|(set_index, positions)| {
            let set = self.sets[*set_index as usize].clone();
            let names: Vec<ObjectToDelete> = positions.iter().map(|&position| objects[position].clone()).collect();
            let options = options.clone();
            async move { set.delete_objects(bucket, &names, options).await }
        })).await;

        // The result of delete operation on all passed objects
        let mut errors: Vec<Option<Error>> = (0..objects.len()).map(|_| None).collect();
        let mut deleted_objects: Vec<DeletedObject> = vec![DeletedObject::default(); objects.len()];
        for ((_, positions), (deleted, mut group_errors)) in groups.iter().zip(results) {
            for (index, &position) in positions.iter().enumerate() {
                errors[position] = group_errors[index].take();
                deleted_objects[position] = deleted[index].clone();
            }
        }

        (deleted_objects, errors)
    }

    // The positions in `objects` of the objects of each set: bulk delete is only possible within one set.
    pub fn positions_by_set(&self, objects: &[ObjectToDelete]) -> Vec<(i32, Vec<usize>)> {
        let mut positions_by_set: HashMap<i32, Vec<usize>> = HashMap::new();
        for (position, object) in objects.iter().enumerate() {
            positions_by_set.entry(self.get_hashed_set_index(&object.object_name)).or_default().push(position);
        }
        positions_by_set.into_iter().collect()
    }

    // CopyObject - copies objects from one hashedSet to another hashedSet, on server side.
    pub async fn copy_object(&self, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        let CopySpec { src_bucket, src_object, dst_bucket, dst_object, mut src_info, src_opts, dst_opts } = spec;
        let src_set = self.get_hashed_set(src_object);
        let dst_set = self.get_hashed_set(dst_object);

        // Check if this request is only metadata update.
        // CopyObjectHandler predicts the outcome of this decision in
        // copyRewritesObjectData(); keep the two in sync.
        if Arc::ptr_eq(&src_set, &dst_set) && src_info.metadata_only && !src_info.legacy
            && let Some(version_only) = in_place_copy(&src_info, &src_opts, &dst_opts) {
            src_info.version_only |= version_only;
            return src_set.copy_object(CopySpec { src_bucket, src_object, dst_bucket, dst_object, src_info, src_opts, dst_opts }).await;
        }

        let put_opts = copy_put_options(&src_info, &dst_opts);
        let Some(put_obj_reader) = src_info.put_obj_reader.as_mut() else {
            return Err(RequestError::InvalidArgument.into());
        };
        dst_set.perform_put_object(dst_bucket, dst_object, exclusive_reader(put_obj_reader), put_opts).await
    }

    pub async fn list_multipart_uploads(&self, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        self.get_hashed_set(args.prefix).list_multipart_uploads(args).await
    }

    pub async fn list_multipart_uploads_exact(&self, _ctx: &Ctx, bucket: &str, object: &str) -> Result<ListMultipartsInfo> {
        self.get_hashed_set(object).list_multipart_uploads_exact(ListUploadsArgs { bucket, prefix: object, key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: MAX_UPLOADS_LIST as i32 }).await
    }

    // Initiate a new multipart upload on a hashedSet based on object name.
    pub async fn new_multipart_upload(&self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult> {
        let set = self.get_hashed_set(object);
        set.new_multipart_upload(bucket, object, options).await
    }

    // PutObjectPart - writes part of an object to hashedSet based on the object name.
    pub async fn put_object_part(&self, part: PartRef<'_>, data: &mut PutObjReader, options: ObjectOptions) -> Result<PartInfo> {
        let set = self.get_hashed_set(part.upload.object);
        set.put_object_part(part, data, options).await
    }

    // GetMultipartInfo - return multipart metadata info uploaded at hashedSet.
    pub async fn get_multipart_info(&self, upload: UploadRef<'_>, options: ObjectOptions) -> Result<MultipartInfo> {
        let set = self.get_hashed_set(upload.object);
        set.get_multipart_info(upload.bucket, upload.object, upload.upload_id, options).await
    }

    // ListObjectParts - lists all uploaded parts to an object in hashedSet.
    pub async fn list_object_parts(&self, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo> {
        let set = self.get_hashed_set(upload.object);
        set.list_object_parts(upload, page, options).await
    }

    // Aborts an in-progress multipart operation on hashedSet based on the object name.
    pub async fn abort_multipart_upload(&self, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        let set = self.get_hashed_set(upload.object);
        set.abort_multipart_upload(upload.bucket, upload.object, upload.upload_id, options).await
    }

    // CompleteMultipartUpload - completes a pending multipart transaction, on hashedSet based on object name.
    pub async fn complete_multipart_upload(&self, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions) -> Result<ObjectInfo> {
        let set = self.get_hashed_set(upload.object);
        set.complete_multipart_upload(upload, &uploaded_parts, options).await
    }
}

// Whether a copy within one set that only changes the metadata is done in place, and whether it only adds a
// reference to the content of the version (CopyObject optimization where we don't create an entire copy
// of the content; legacy objects are not self referenced in this manner).
pub fn in_place_copy(src_info: &ObjectInfo, src_opts: &ObjectOptions, dst_opts: &ObjectOptions) -> Option<bool> {
    // Version ID is set for the destination and source == destination version ID: perform an in-place update.
    if !dst_opts.version_id.is_empty() && src_opts.version_id == dst_opts.version_id {
        return Some(false);
    }
    // Destination is not versioned and source version ID is empty: perform an in-place update.
    if !dst_opts.versioned && src_opts.version_id.is_empty() {
        return Some(false);
    }
    (dst_opts.versioned && src_opts.version_id != dst_opts.version_id && !src_info.legacy).then_some(true)
}

// The options of the put that copies the content of an object to its destination.
pub fn copy_put_options(src_info: &ObjectInfo, dst_opts: &ObjectOptions) -> ObjectOptions {
    ObjectOptions {
        server_side_encryption: dst_opts.server_side_encryption.clone(),
        user_defined: src_info.user_defined.clone(),
        versioned: dst_opts.versioned,
        version_suspended: dst_opts.version_suspended,
        version_id: dst_opts.version_id.clone(),
        m_time: dst_opts.m_time,
        no_lock: dst_opts.no_lock,
        encrypt_fn: dst_opts.encrypt_fn.clone(),
        want_checksum: dst_opts.want_checksum.clone(),
        want_server_side_checksum_type: dst_opts.want_server_side_checksum_type,
        preserve_e_tag: dst_opts.preserve_e_tag.clone(),
        replication_request: dst_opts.replication_request,
        replica_lock_reconcile: dst_opts.replica_lock_reconcile,
        data_movement: dst_opts.data_movement,
        replica_object_info: dst_opts.replica_object_info.clone(),
        replica_content_guard: dst_opts.replica_content_guard.clone(),
        ..Default::default()
    }
}

// PutObjReader is shared (Arc) in ObjectInfo; putObject needs exclusive access.
pub fn exclusive_reader(put_obj_reader: &mut Arc<PutObjReader>) -> &mut PutObjReader {
    if Arc::get_mut(put_obj_reader).is_none() {
        // TODO(compile): shared reader; sealMD5Fn (a non-Clone Box) cannot be carried over to the private copy
        *put_obj_reader = Arc::new(PutObjReader { reader: put_obj_reader.reader.clone(), raw_reader: put_obj_reader.raw_reader.clone(), checksum_reader: put_obj_reader.checksum_reader.clone(), seal_md5_fn: None });
    }
    Arc::get_mut(put_obj_reader).unwrap()
}

pub fn formats_to_drives_info(endpoints: &Endpoints, formats: &[Option<FormatErasureV3>], s_errs: &[Option<Error>]) -> Vec<admin_types::HealDriveInfo> {
    let mut before_drives: Vec<admin_types::HealDriveInfo> = vec![admin_types::HealDriveInfo::default(); endpoints.len()];
    // Existing formats are available (i.e. ok), so save it in
    // result, also populate disks to be healed.
    for (i, format) in formats.iter().enumerate() {
        let drive = endpoints.get_string(i as i64);
        let mut state = admin_types::DRIVE_STATE_CORRUPT.to_string();
        if format.is_some() {
            state = admin_types::DRIVE_STATE_OK.to_string();
        } else if s_errs[i].as_ref().is_some_and(|error| error.to_string() == StorageError::UnformattedDisk.to_string()) {
            state = admin_types::DRIVE_STATE_MISSING.to_string();
        } else if s_errs[i].as_ref().is_some_and(|error| error.to_string() == StorageError::DiskNotFound.to_string()) {
            state = admin_types::DRIVE_STATE_OFFLINE.to_string();
        }
        before_drives[i] = admin_types::HealDriveInfo {
            uuid: (|| -> String {
                if let Some(format) = format {
                    return format.erasure.this.clone();
                }
                String::new()
            })(),
            endpoint: drive,
            state: state,
            ..Default::default()
        };
    }

    before_drives
}
