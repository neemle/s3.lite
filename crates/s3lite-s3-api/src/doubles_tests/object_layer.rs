use super::*;

#[async_trait]
impl ObjectLayer for ScriptedObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        static SYS: std::sync::OnceLock<s3lite_kernel::domain::kernel::sysdirs::SysDirs> = std::sync::OnceLock::new();
        SYS.get_or_init(|| s3lite_kernel::domain::kernel::sysdirs::SysDirs::new(".s3lite.sys").expect("the system directory of the double"))
    }
    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        self.calls.lock().push(format!("new_ns_lock {bucket} {}", objects.join(",")));
        self.locker.clone()
    }
    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        self.calls.lock().push(format!("new_object_ns_lock {bucket} {object}"));
        self.locker.clone()
    }
    async fn lock_objects(&self, ctx: &Ctx, reqs: &[ObjectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        self.calls.lock().push(format!("lock_objects {}", reqs.len()));
        if let Some(error) = self.lock_objects_error.lock().take() {
            return Err(error);
        }
        let locker = self.locker.clone();
        Ok((LockContext::default(), Box::new(move || locker.calls.lock().push("unlock_objects".to_owned()))))
    }
    async fn prepare_copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        self.calls.lock().push("prepare_copy_object".to_owned());
        self.copy_plan.lock().take().unwrap_or_else(|| Ok(CopyObjectPlan::default()))
    }
    async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        self.calls.lock().push("shutdown".to_string());
        Ok(())
    }
    async fn ns_scanner(&self, ctx: &Ctx, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, want_cycle: u32, scan_mode: admin_types::HealScanMode) -> Result<()> {
        self.calls.lock().push(format!("ns_scanner {want_cycle}"));
        Ok(())
    }
    fn backend_info(&self) -> admin_types::BackendInfo {
        self.backend.clone()
    }
    fn legacy(&self) -> bool {
        false
    }
    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        self.calls.lock().push(format!("storage_info {metrics}"));
        self.storage.clone()
    }
    async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        self.calls.lock().push(format!("local_storage_info {metrics}"));
        self.storage.clone()
    }
    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        self.calls.lock().push(format!("make_bucket {bucket}"));
        self.made_buckets.lock().push((bucket.into(), options));
        if let Some(error) = self.make_bucket_error.lock().take() {
            return Err(error);
        }
        if self.bucket.is_some() {
            return Err(BucketExists { bucket: bucket.into(), ..Default::default() }.into());
        }
        Ok(())
    }
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        self.calls.lock().push(format!("get_bucket_info {bucket}"));
        if let Some(error) = self.bucket_info_error.lock().take() {
            return Err(error);
        }
        self.bucket.clone().ok_or_else(|| anyhow!("no such bucket: {bucket}"))
    }
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        self.calls.lock().push("list_buckets".to_string());
        self.listing_fail.as_ref().map_or_else(|| Ok(self.buckets.clone()), |why| Err(anyhow!(why.clone())))
    }
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        self.calls.lock().push(format!("delete_bucket {bucket}"));
        self.deleted_buckets.lock().push((bucket.into(), options));
        if self.bucket_not_empty {
            return Err(BucketNotEmpty { bucket: bucket.into(), ..Default::default() }.into());
        }
        Ok(())
    }
    async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        self.calls.lock().push(format!("list_objects {} {} {}", args.prefix, args.marker, args.max_keys));
        self.listing_fail.as_ref().map_or(Ok(self.listing.clone()), |why| Err(anyhow!(why.clone())))
    }
    async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        self.calls.lock().push(format!("list_objects_v2 {} {} {}", args.prefix, args.continuation_token, args.max_keys));
        self.listing_fail.as_ref().map_or(Ok(self.listing_v2.clone()), |why| Err(anyhow!(why.clone())))
    }
    async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        self.calls.lock().push(format!("list_object_versions {} {} {} {}", args.prefix, args.marker, args.version_marker, args.max_keys));
        self.listing_fail.as_ref().map_or(Ok(self.versions.clone()), |why| Err(anyhow!(why.clone())))
    }
    async fn walk(&self, ctx: &Ctx, scope: BucketPrefix<'_>, results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>, options: WalkOptions) -> Result<()> {
        self.calls.lock().push(format!("walk {}", scope.bucket));
        Ok(())
    }
    async fn get_object_n_info(&self, ctx: &Ctx, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader> {
        if let Some(change) = self.during_lookup.lock().take() {
            change();
        }
        if let Some(error) = self.object_read_error.lock().take() {
            self.calls.lock().push(format!("get_object_n_info {} {}", object.bucket, object.object));
            return Err(error);
        }
        let Some(stored) = &self.stored_object else {
            return Err(self.not_scripted("get_object_n_info"));
        };
        self.calls.lock().push(format!("get_object_n_info {} {}", object.bucket, object.object));
        let info = &stored.info;
        if (object.bucket, object.object) != (info.bucket.as_str(), info.name.as_str()) {
            return Err(ObjectNotFound { bucket: object.bucket.into(), object: object.object.into(), ..Default::default() }.into());
        }
        if !self.skip_read_precondition.load(std::sync::atomic::Ordering::Relaxed)
            && let Some(check) = options.check_precond_fn
            && check(info.clone()).await
        {
            return Err(PreConditionFailed {}.into());
        }
        if let Some(error) = self.open_after_info_error.lock().take() {
            return Err(error);
        }
        let (offset, length) = request.rs.get_offset_length(stored.data.len() as i64)?;
        let mut data = stored.data[offset as usize..(offset + length) as usize].to_vec();
        let reader: Box<dyn tokio::io::AsyncRead + Send + Unpin> = if let Some(bytes) = self.read_error_after {
            data.truncate(bytes);
            Box::new(tokio::io::AsyncReadExt::chain(std::io::Cursor::new(data), FailedBody))
        } else {
            Box::new(std::io::Cursor::new(data))
        };
        let closed = self.read_closed.clone();
        Ok(GetObjectReader {
            reader,
            obj_info: info.clone(),
            clean_up_fns: vec![Box::new(move || closed.notify_one())],
            once: std::sync::Once::new(),
        })
    }
    async fn get_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(change) = self.during_lookup.lock().take() {
            change();
        }
        self.calls.lock().push(format!("get_object_info {bucket} {object}"));
        self.object_info_versions.lock().push(options.version_id);
        if let Some(error) = self.object_info_error.lock().take() {
            return Err(error);
        }
        self.object.clone().ok_or_else(|| ObjectNotFound { bucket: bucket.into(), object: object.into(), ..Default::default() }.into())
    }
    async fn put_object(&self, ctx: &Ctx, object: ObjectRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        self.calls.lock().push(format!("put_object {}", object.object));
        self.check_write_condition(object, &options).await?;
        let stored = StoredUpload::read(&data, options).await?;
        let mut written = self.written.clone();
        written.user_defined.extend(stored.options.user_defined.clone());
        self.put_writes.lock().push(stored);
        Ok(written)
    }
    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        self.calls.lock().push("copy_object".to_string());
        let mut bytes = Vec::new();
        let mut written = self.written.clone();
        if !spec.src_info.metadata_only {
            let put = spec.src_info.put_obj_reader.as_ref().expect("the copy has a put reader");
            let reader = put.reader.clone().expect("the copy has a body reader");
            tokio::io::AsyncReadExt::read_to_end(&mut s3lite_services::internal::hash::ArcReaderIo(reader), &mut bytes).await?;
            let etag = put.md5_current_hex_string();
            if !etag.is_empty() {
                written.e_tag = etag;
            }
        }
        written.user_defined = spec.src_info.user_defined;
        self.copy_writes.lock().push(StoredCopy {
            bytes, checksum: spec.src_info.checksum, metadata_only: spec.src_info.metadata_only,
            metadata: written.user_defined.clone(), options: spec.dst_opts,
        });
        Ok(written)
    }
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.calls.lock().push(format!("delete_object {bucket} {object}"));
        self.single_deletes.lock().push(options.clone());
        if let Some(error) = self.delete_error.lock().take() {
            return Err(error);
        }
        if let (Some(check), Some(current)) = (&options.check_precond_fn, &self.object)
            && check(current.clone()).await
        {
            return Err(PreConditionFailed {}.into());
        }
        if let Some(current) = &self.object {
            if let Some(enforce) = options.eval_retention_bypass_fn {
                enforce(current.clone(), None).await?;
            }
            if let Some(evaluate) = options.eval_metadata_fn {
                let (_, replication, error) = evaluate(current.clone(), None).await;
                self.delete_replication.lock().push(replication);
                if let Some(error) = error {
                    return Err(error);
                }
            }
        }
        Ok(self.written.clone())
    }
    async fn delete_objects(&self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        self.calls.lock().push(format!("delete_objects {bucket} {}", objects.len()));
        self.bulk_deletes.lock().push(objects);
        self.bulk_delete_options.lock().push(options);
        let mut errors = std::mem::take(&mut *self.delete_errors.lock());
        errors.resize_with(self.deleted.len(), || None);
        (self.deleted.clone(), errors)
    }
    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        self.calls.lock().push(format!("transition_object {bucket} {object}"));
        Ok(())
    }
    async fn restore_transitioned_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        self.calls.lock().push(format!("restore_transitioned_object {bucket} {object}"));
        self.restore_options.lock().push(options);
        self.restore_failure.lock().take().map_or(Ok(()), Err)
    }
    async fn restore_request(&self, ctx: &Ctx, object: ObjectRef<'_>, options: ObjectOptions, target: ObjectInfo) -> Result<RestoreRequestStatus> {
        self.calls.lock().push(format!("restore_request {}", object.object));
        self.restore_registration.lock().take().unwrap_or_else(|| {
            Ok(RestoreRequestStatus { obj_info: self.written.clone(), ..Default::default() })
        })
    }
    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        self.calls.lock().push(format!("list_multipart_uploads {}", args.bucket));
        self.listing_fail.as_ref().map_or(Ok(self.uploads.clone()), |why| Err(anyhow!(why.clone())))
    }
    async fn new_multipart_upload(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult> {
        self.calls.lock().push(format!("new_multipart_upload {bucket} {object}"));
        self.check_write_condition(ObjectRef::new(bucket, object), &options).await?;
        self.new_upload_options.lock().push(options);
        Ok(self.new_upload.clone())
    }
    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        self.calls.lock().push("copy_object_part".to_string());
        let data = spec.copy.src_info.put_obj_reader.as_deref().expect("the part copy has a body reader");
        let stored = StoredUpload::read(data, spec.copy.dst_opts).await?;
        self.copied_parts.lock().push((spec.start_offset, spec.length, stored));
        Ok(self.part.clone())
    }
    async fn put_object_part(&self, ctx: &Ctx, part: PartRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<PartInfo> {
        self.calls.lock().push(format!("put_object_part {} {}", part.upload.upload_id, part.part_id));
        let stored = StoredUpload::read(&data, options).await?;
        self.part_writes.lock().push(stored);
        Ok(self.part.clone())
    }
    async fn get_multipart_info(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<MultipartInfo> {
        self.calls.lock().push(format!("get_multipart_info {}", upload.upload_id));
        self.multipart_info_error.lock().take().map_or_else(|| Ok(self.upload.clone()), Err)
    }
    async fn list_object_parts(&self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo> {
        self.calls.lock().push(format!("list_object_parts {}", upload.upload_id));
        self.listing_fail.as_ref().map_or(Ok(self.parts.clone()), |why| Err(anyhow!(why.clone())))
    }
    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        self.calls.lock().push(format!("abort_multipart_upload {}", upload.upload_id));
        self.abort_error.lock().take().map_or(Ok(()), Err)
    }
    async fn complete_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions) -> Result<ObjectInfo> {
        self.calls.lock().push(format!("complete_multipart_upload {} {}", upload.upload_id, uploaded_parts.len()));
        if let Some(error) = self.complete_error.lock().take() {
            return Err(error);
        }
        self.check_write_condition(ObjectRef::new(upload.bucket, upload.object), &options).await?;
        if let Some(gate) = &self.complete_gate {
            gate.notified().await;
        }
        Ok(self.written.clone())
    }
    fn get_disks(&self, pool_idx: i32, set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        Err(self.not_scripted("get_disks"))
    }
    fn set_drive_counts(&self) -> Vec<i32> {
        self.drive_counts.clone()
    }
    async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        Err(self.not_scripted("heal_format"))
    }
    async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        Err(self.not_scripted("heal_bucket"))
    }
    async fn heal_object(&self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        (admin_types::HealResultItem::default(), Some(self.not_scripted("heal_object")))
    }
    async fn heal_objects(&self, ctx: &Ctx, scope: BucketPrefix<'_>, options: admin_types::HealOpts, f: HealObjectFn) -> Result<()> {
        Err(self.not_scripted("heal_objects"))
    }
    async fn check_abandoned_parts(&self, ctx: &Ctx, bucket: &str, object: &str, options: admin_types::HealOpts) -> Result<()> {
        self.calls.lock().push(format!("check_abandoned_parts {bucket} {object}"));
        Ok(())
    }
    async fn health(&self, ctx: &Ctx, options: HealthOptions) -> HealthResult {
        self.calls.lock().push("health".to_string());
        self.health.clone()
    }
    async fn put_object_metadata(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.calls.lock().push(format!("put_object_metadata {bucket} {object}"));
        if let Some(error) = self.object_metadata_error.lock().take() {
            return Err(error);
        }
        if let (Some(current), Some(eval)) = (&self.object, options.eval_metadata_fn) {
            let (updated, _, error) = eval(current.clone(), None).await;
            if let Some(error) = error {
                return Err(error);
            }
            self.updated_object_metadata.lock().push(updated.clone());
            return Ok(updated);
        }
        Ok(self.written.clone())
    }
    async fn decom_tiered_object(&self, ctx: &Ctx, object: ObjectRef<'_>, file_info: FileInfo, options: ObjectOptions) -> Result<()> {
        self.calls.lock().push(format!("decom_tiered_object {}", object.object));
        Ok(())
    }
    async fn put_object_tags(&self, ctx: &Ctx, object: ObjectRef<'_>, tags: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.calls.lock().push(format!("put_object_tags {} {tags}", object.object));
        self.tag_options.lock().push(options);
        self.tag_write_error.lock().take().map_or_else(|| Ok(self.written.clone()), Err)
    }
    async fn get_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<Option<tags::Tags>> {
        self.calls.lock().push(format!("get_object_tags {bucket} {object}"));
        self.tag_read_error.lock().take().map_or_else(|| Ok(self.object_tags.clone()), Err)
    }
    async fn delete_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.calls.lock().push(format!("delete_object_tags {bucket} {object}"));
        self.tag_options.lock().push(options);
        self.tag_write_error.lock().take().map_or_else(|| Ok(self.written.clone()), Err)
    }
}
