use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_sets::erasure_sets::ErasureSets;
use crate::erasure_sets::disk_hash::{copy_put_options, exclusive_reader, hash_key, in_place_copy, set_index};

impl ErasureSets {
// Returns always a same erasure coded set for a given input.
    pub fn get_hashed_set_index(&self, input: &str) -> i32 {
        let (algo, sets) = (&self.distribution_algo, self.sets.len() as i32);
        match &self.deps.shard_format {
            Some(format) => set_index(format.as_ref(), algo, input, sets, self.deployment_id),
            None => hash_key(algo, input, sets, self.deployment_id),
        }
    }

// Returns always a same erasure coded set for a given input.
    pub fn get_hashed_set(&self, input: &str) -> Arc<ErasureObjects> {
        self.sets[self.get_hashed_set_index(input) as usize].clone()
    }
}

// --- Object Operations ---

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

// GetObjectInfoFull - GetObjectInfo that returns the ObjectInfo together with the error.
    pub async fn get_object_info_full(&self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> (ObjectInfo, Option<Error>) {
        let set = self.get_hashed_set(object);
        set.get_object_info_full(bucket, object, options).await
    }

pub async fn delete_prefix(&self, _ctx: &Ctx, bucket: &str, prefix: &str) -> Result<()> {
        self.delete_prefix_best_effort(bucket, prefix).await;
        Ok(())
    }

    async fn delete_prefix_best_effort(&self, bucket: &str, prefix: &str) {
        let futs = self.sets.iter().map(|set| async move {
            // This is a force delete, no reason to throw errors.
            let _ = set.delete_object(bucket, prefix, ObjectOptions { delete_prefix: true, ..Default::default() }).await;
        });
        futures::future::join_all(futs).await;
    }

// DeleteObject - deletes an object from the hashedSet based on the object name.
pub async fn delete_object(&self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if options.delete_all_versions {
            return Err(err_delete_all_unsupported());
        }
        if options.delete_prefix && !options.delete_prefix_object {
            self.delete_prefix_best_effort(bucket, object).await;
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
    pub(super) fn positions_by_set(&self, objects: &[ObjectToDelete]) -> Vec<(i32, Vec<usize>)> {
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
            && let Some(version_only) = in_place_copy(&src_opts, &dst_opts) {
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
