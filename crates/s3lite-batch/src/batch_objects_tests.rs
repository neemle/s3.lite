use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions,
};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo,
    ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo,
    NewMultipartUploadResult, ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use crate::admin_types;
use crate::s3_client::pkg::tags;
use anyhow::{Error, Result};
use std::sync::Arc;
use s3lite_ctx::Ctx;
use async_trait::async_trait;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_ports::ports::object::BucketPrefix;
use s3lite_ports::ports::object::UploadRef;
use s3lite_ports::ports::object::PartRef;
use s3lite_ports::ports::object::PartsPage;
use s3lite_ports::ports::object::CopySpec;
use s3lite_ports::ports::object::CopyPartSpec;
use s3lite_ports::ports::object::ReadRequest;
use s3lite_ports::ports::object::ListObjectsArgs;
use s3lite_ports::ports::object::ListObjectsV2Args;
use s3lite_ports::ports::object::ListVersionsArgs;
use s3lite_ports::ports::object::ListUploadsArgs;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{LazyLock, Mutex};

#[derive(Default)]
pub(crate) struct BatchObjects {
    pub(crate) documents: Mutex<HashMap<String, Vec<u8>>>,
    pub(crate) reads: Mutex<Vec<String>>,
    pub(crate) write_paths: Mutex<Vec<String>>,
    pub(crate) bad_reads: Mutex<HashSet<String>>,
    pub(crate) bad_writes: Mutex<HashSet<String>>,
    // How long a stored object takes to arrive: a run must cut a save that overruns its limit.
    pub(crate) save_delay: Mutex<std::time::Duration>,
    // The listing a walk answers with, and the buckets the store knows.
    pub(crate) listed: Mutex<Vec<ObjectInfo>>,
    pub(crate) walk_error: Mutex<bool>,
    // The walk answers that the bucket of the job is not there at all.
    pub(crate) walk_missing_bucket: Mutex<bool>,
    // The walk also reports that one of its keys could not be listed.
    pub(crate) walk_item_error: Mutex<bool>,
    // The prefix whose walk panics: a supervised loop must survive it.
    pub(crate) walk_panics: Mutex<String>,
    pub(crate) walks: Mutex<Vec<(String, String)>>,
    // What a replicated write refuses: the marker of a pull, the upload it starts, its completion.
    pub(crate) pull_delete_error: Mutex<bool>,
    pub(crate) upload_error: Mutex<bool>,
    pub(crate) complete_error: Mutex<bool>,
    // When set, a walk hands every item it found to the filter of its caller and yields only what the filter takes.
    pub(crate) walk_applies_filter: Mutex<bool>,
    pub(crate) deleted: Mutex<Vec<(String, String)>>,
    pub(crate) delete_error: Mutex<bool>,
    // The version deletes and purges a batch expire run asked for: (bucket, object,
    // the version ID it names, whether it was the purge of a whole key).
    pub(crate) version_deletes: Mutex<Vec<(String, String, String, bool)>>,
    // What the next version delete or purge answers instead of removing; "" removes it.
    // The last answer repeats once the list is used up.
    pub(crate) delete_answers: Mutex<VecDeque<String>>,
    // What each purge of a key reports it removed: (versions, markers). The last entry
    // repeats once the list is used up.
    pub(crate) purge_removed: Mutex<VecDeque<(usize, usize)>>,
    pub(crate) buckets: Mutex<HashSet<String>>,
    pub(crate) bucket_error: Mutex<bool>,
    // Whether the buckets this store knows keep versions. A replication job compares this with the
    // answer of its far end before it starts.
    pub(crate) local_versioning: Mutex<bool>,
    // The version a reader opened for a push reports: the metadata of the copy it is reading.
    pub(crate) opened: Mutex<HashMap<String, ObjectInfo>>,
    // The version a key rotation reads and writes back, and what the copy it asked for was.
    pub(crate) versions: Mutex<HashMap<String, ObjectInfo>>,
    pub(crate) infos_read: Mutex<Vec<String>>,
    pub(crate) bad_infos: Mutex<HashSet<String>>,
    pub(crate) copies: Mutex<Vec<(String, ObjectInfo, ObjectOptions)>>,
    pub(crate) bad_copies: Mutex<HashSet<String>>,
    // What a pull wrote into this cluster: the key and the options the write carried.
    pub(crate) puts: Mutex<Vec<(String, ObjectOptions)>>,
    // A write of a version that this cluster keeps under Object Lock.
    pub(crate) locked_writes: Mutex<HashSet<String>>,
    // The multipart uploads a pull started here, the parts it wrote, and what it completed or aborted.
    pub(crate) uploads: Mutex<Vec<(String, String)>>,
    pub(crate) parts: Mutex<Vec<(String, i32, Vec<u8>)>>,
    pub(crate) completed: Mutex<Vec<(String, Vec<CompletePart>)>>,
    pub(crate) aborted: Mutex<Vec<String>>,
    pub(crate) abort_error: Mutex<bool>,
    // The deletes of a key this store is asked for, with the options each one carried.
    pub(crate) delete_options: Mutex<Vec<(String, String, ObjectOptions)>>,
}

impl BatchObjects {
    fn unused(&self) -> ! {
        panic!("batch job code called an unrelated object-layer operation")
    }

    // The answer the store gives to the next version delete or purge.
    fn next_answer(&self) -> String {
        let mut answers = self.delete_answers.lock().unwrap();
        match answers.len() {
            0 => String::new(),
            1 => answers[0].clone(),
            _ => answers.pop_front().expect("more than one answer"),
        }
    }

    // What the next purge of a key reports it removed.
    fn next_removed(&self) -> (usize, usize) {
        let mut removed = self.purge_removed.lock().unwrap();
        match removed.len() {
            0 => (0, 0),
            1 => removed[0],
            _ => removed.pop_front().expect("more than one entry"),
        }
    }

    // What the store answers to a version delete or to a purge of a key: "" removes it,
    // the rest are the failures a batch expire run has to tell apart.
    fn answer_delete(&self, bucket: &str, object: &str, version_id: &str) -> Result<ObjectInfo> {
        match self.next_answer().as_str() {
            "" => Ok(ObjectInfo::default()),
            "locked" => Err(s3lite_types::cmd::ObjectLocked { bucket: bucket.into(), object: object.into(), version_id: version_id.into(), ..Default::default() }.into()),
            "version gone" => Err(s3lite_types::cmd::VersionNotFound { bucket: bucket.into(), object: object.into(), version_id: version_id.into(), ..Default::default() }.into()),
            "object gone" => Err(s3lite_types::cmd::ObjectNotFound { bucket: bucket.into(), object: object.into(), ..Default::default() }.into()),
            "transitioned" => Err(crate::DeleteAllError::DeleteAllTiered.into()),
            "changed" => Err(crate::DeleteAllError::DeleteAllChanged.into()),
            "budget" => Err(crate::DeleteAllError::DeleteAllBudget.into()),
            "outage" => Err(crate::batch_unavailable("the meta volume is down", Some(anyhow::anyhow!("a drive is down"))).expect("an unavailable store")),
            _ => Err(anyhow::anyhow!("the meta volume refused the delete")),
        }
    }
}

#[async_trait]
impl ObjectLayer for BatchObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        static SYS_DIRS: LazyLock<SysDirs> = LazyLock::new(SysDirs::standard);
        &SYS_DIRS
    }

    fn new_ns_lock(&self, _bucket: &str, _objects: &[&str]) -> Arc<dyn RWLocker> {
        Arc::new(BatchLock)
    }

    fn new_object_ns_lock(&self, _bucket: &str, _object: &str) -> Arc<dyn RWLocker> {
        Arc::new(BatchLock)
    }

    async fn lock_objects(
        &self,
        _ctx: &Ctx,
        _reqs: &[ObjectLockRequest],
    ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        self.unused()
    }

    async fn prepare_copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        self.unused()
    }

    async fn shutdown(&self, _ctx: &Ctx) -> Result<()> {
        self.unused()
    }

    async fn ns_scanner(
        &self,
        _ctx: &Ctx,
        _updates: tokio::sync::mpsc::Sender<DataUsageInfo>,
        _want_cycle: u32,
        _scan_mode: admin_types::HealScanMode,
    ) -> Result<()> {
        self.unused()
    }

    fn backend_info(&self) -> admin_types::BackendInfo {
        self.unused()
    }

    fn legacy(&self) -> bool {
        self.unused()
    }

    async fn storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        self.unused()
    }

    async fn local_storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        self.unused()
    }

    async fn make_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: MakeBucketOptions) -> Result<()> {
        self.unused()
    }

    async fn get_bucket_info(&self, _ctx: &Ctx, bucket: &str, _options: BucketOptions) -> Result<BucketInfo> {
        if *self.bucket_error.lock().unwrap() {
            return Err(anyhow::anyhow!("the bucket index is not readable"));
        }
        if !self.buckets.lock().unwrap().contains(bucket) {
            return Err(s3lite_types::cmd::BucketNotFound { bucket: bucket.into(), ..Default::default() }.into());
        }
        Ok(BucketInfo { name: bucket.into(), versioning: *self.local_versioning.lock().unwrap(), ..Default::default() })
    }

    async fn list_buckets(&self, _ctx: &Ctx, _options: BucketOptions) -> Result<Vec<BucketInfo>> {
        self.unused()
    }

    async fn delete_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: DeleteBucketOptions) -> Result<()> {
        self.unused()
    }

    async fn list_objects(&self, _ctx: &Ctx, _args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        self.unused()
    }

    async fn list_objects_v2(&self, _ctx: &Ctx, _args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        self.unused()
    }

    async fn list_object_versions(&self, _ctx: &Ctx, _args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        self.unused()
    }

    async fn walk(
        &self,
        _ctx: &Ctx,
        scope: BucketPrefix<'_>,
        results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        options: WalkOptions,
    ) -> Result<()> {
        self.walks.lock().unwrap().push((scope.bucket.into(), scope.prefix.into()));
        let panic_prefix = self.walk_panics.lock().unwrap().clone();
        if !panic_prefix.is_empty() && scope.prefix == panic_prefix {
            panic!("the walk of {panic_prefix} fell over");
        }
        if *self.walk_error.lock().unwrap() {
            return Err(anyhow::anyhow!("the walk of the meta volume failed"));
        }
        if *self.walk_missing_bucket.lock().unwrap() {
            return Err(s3lite_types::cmd::BucketNotFound { bucket: scope.bucket.into(), ..Default::default() }.into());
        }
        let items = self.listed.lock().unwrap().clone();
        let applies = *self.walk_applies_filter.lock().unwrap();
        for item in items {
            if applies && !options.filter.as_ref().expect("a walk that applies a filter is asked for one")(walked_info(&item)) {
                continue;
            }
            results.send(ItemOrErr { item, err: None }).await?;
        }
        if *self.walk_item_error.lock().unwrap() {
            results.send(ItemOrErr { item: ObjectInfo::default(), err: Some(anyhow::anyhow!("a drive is down")) }).await?;
        }
        Ok(())
    }

    async fn get_object_n_info(
        &self,
        _ctx: &Ctx,
        object: ObjectRef<'_>,
        _request: ReadRequest,
        _options: ObjectOptions,
    ) -> Result<GetObjectReader> {
        self.reads.lock().unwrap().push(object.object.to_owned());
        if self.bad_reads.lock().unwrap().contains(object.object) {
            return Err(anyhow::anyhow!("metadata read failed"));
        }
        let bytes = self.documents.lock().unwrap().get(object.object).cloned().ok_or_else(|| {
            s3lite_types::cmd::ObjectNotFound {
                bucket: object.bucket.into(), object: object.object.into(), ..Default::default()
            }
        })?;
        Ok(GetObjectReader {
            reader: Box::new(std::io::Cursor::new(bytes)),
            obj_info: self.opened.lock().unwrap().get(object.object).cloned().unwrap_or_default(),
            clean_up_fns: Vec::new(),
            once: std::sync::Once::new(),
        })
    }

    async fn get_object_info(&self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions)
        -> Result<ObjectInfo> {
        self.infos_read.lock().unwrap().push(format!("{object}?{}", options.version_id));
        if self.bad_infos.lock().unwrap().contains(object) {
            return Err(anyhow::anyhow!("the version cannot be read"));
        }
        match self.versions.lock().unwrap().get(object) {
            Some(info) => Ok(info.clone()),
            None => Err(s3lite_types::cmd::ObjectNotFound { bucket: bucket.into(), object: object.into(), ..Default::default() }.into()),
        }
    }

    async fn put_object(
        &self,
        _ctx: &Ctx,
        object: ObjectRef<'_>,
        data: PutObjReader,
        options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        let delay = *self.save_delay.lock().unwrap();
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        self.write_paths.lock().unwrap().push(object.object.to_owned());
        self.puts.lock().unwrap().push((object.object.to_owned(), options));
        if self.bad_writes.lock().unwrap().contains(object.object) {
            return Err(anyhow::anyhow!("metadata write failed"));
        }
        if self.locked_writes.lock().unwrap().contains(object.object) {
            return Err(s3lite_types::cmd::ObjectLocked { bucket: object.bucket.into(), object: object.object.into(), ..Default::default() }.into());
        }
        let mut bytes = Vec::new();
        let mut reader = data.reader.as_ref().expect("serialized object reader").as_ref();
        std::io::Read::read_to_end(&mut reader, &mut bytes)?;
        self.documents.lock().unwrap().insert(object.object.into(), bytes);
        Ok(ObjectInfo::default())
    }

    async fn copy_object(&self, _ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        if self.bad_copies.lock().unwrap().contains(spec.dst_object) {
            return Err(anyhow::anyhow!("the store refused the copy"));
        }
        let written = spec.src_info.clone();
        self.copies.lock().unwrap().push((spec.dst_object.into(), written.clone(), spec.dst_opts.clone()));
        Ok(written)
    }

    async fn delete_object(
        &self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        self.delete_options.lock().unwrap().push((bucket.into(), object.into(), options.clone()));
        if options.replication_request {
            if *self.pull_delete_error.lock().unwrap() {
                return Err(anyhow::anyhow!("the target will not take the replicated marker"));
            }
            // A pull writing the delete marker of a version: the marker hides whatever the
            // key holds here; this store decides nothing else about it.
            return Ok(ObjectInfo::default());
        }
        if options.delete_all_versions || !options.version_id.is_empty() {
            self.version_deletes.lock().unwrap().push((bucket.into(), object.into(), options.version_id.clone(), options.delete_all_versions));
            if let Some(outcome) = &options.delete_all_result {
                let (removed, markers) = self.next_removed();
                let mut outcome = outcome.lock();
                outcome.removed = removed;
                outcome.markers = markers;
                outcome.started = true;
            }
            return self.answer_delete(bucket, object, &options.version_id);
        }
        assert!(options.delete_prefix && options.delete_prefix_object, "a batch document is removed by an exact prefix delete");
        self.deleted.lock().unwrap().push((bucket.into(), object.into()));
        if *self.delete_error.lock().unwrap() {
            return Err(anyhow::anyhow!("the meta volume is not writable"));
        }
        // An exact prefix delete of a document that is not there changes nothing, as in the real store.
        self.documents.lock().unwrap().remove(object);
        Ok(ObjectInfo::default())
    }

    async fn delete_objects(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _objects: Vec<ObjectToDelete>,
        _options: ObjectOptions,
    ) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        self.unused()
    }

    async fn transition_object(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions) -> Result<()> {
        self.unused()
    }

    async fn restore_transitioned_object(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<()> {
        self.unused()
    }

    async fn restore_request(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _options: ObjectOptions,
        _target: ObjectInfo,
    ) -> Result<RestoreRequestStatus> {
        self.unused()
    }

    async fn list_multipart_uploads(&self, _ctx: &Ctx, _args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        self.unused()
    }

    async fn new_multipart_upload(
        &self,
        _ctx: &Ctx,
        bucket: &str,
        object: &str,
        _options: ObjectOptions,
    ) -> Result<NewMultipartUploadResult> {
        self.uploads.lock().unwrap().push((bucket.into(), object.into()));
        if *self.upload_error.lock().unwrap() {
            return Err(anyhow::anyhow!("the target will not start an upload"));
        }
        Ok(NewMultipartUploadResult { upload_id: format!("upload-of-{object}"), ..Default::default() })
    }

    async fn copy_object_part(&self, _ctx: &Ctx, _spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        self.unused()
    }

    async fn put_object_part(
        &self,
        _ctx: &Ctx,
        part: PartRef<'_>,
        data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<PartInfo> {
        let mut bytes = Vec::new();
        let mut reader = data.reader.as_ref().expect("serialized part reader").as_ref();
        std::io::Read::read_to_end(&mut reader, &mut bytes)?;
        self.parts.lock().unwrap().push((part.upload.upload_id.into(), part.part_id, bytes));
        Ok(PartInfo { part_number: part.part_id, e_tag: format!("part-{}-etag", part.part_id), ..Default::default() })
    }

    async fn get_multipart_info(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _options: ObjectOptions,
    ) -> Result<MultipartInfo> {
        self.unused()
    }

    async fn list_object_parts(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _page: PartsPage,
        _options: ObjectOptions,
    ) -> Result<ListPartsInfo> {
        self.unused()
    }

    async fn abort_multipart_upload(&self, _ctx: &Ctx, upload: UploadRef<'_>, _options: ObjectOptions) -> Result<()> {
        self.aborted.lock().unwrap().push(upload.upload_id.into());
        if *self.abort_error.lock().unwrap() {
            return Err(anyhow::anyhow!("the store will not drop the upload"));
        }
        Ok(())
    }

    async fn complete_multipart_upload(
        &self,
        _ctx: &Ctx,
        upload: UploadRef<'_>,
        uploaded_parts: Vec<CompletePart>,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        self.completed.lock().unwrap().push((upload.upload_id.into(), uploaded_parts));
        if *self.complete_error.lock().unwrap() {
            return Err(anyhow::anyhow!("the target will not close the upload"));
        }
        Ok(ObjectInfo::default())
    }

    fn get_disks(&self, _pool_idx: i32, _set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        self.unused()
    }

    fn set_drive_counts(&self) -> Vec<i32> {
        self.unused()
    }

    async fn heal_format(&self, _ctx: &Ctx, _dry_run: bool) -> Result<admin_types::HealResultItem> {
        self.unused()
    }

    async fn heal_bucket(
        &self, _ctx: &Ctx, _bucket: &str, _options: admin_types::HealOpts,
    ) -> Result<admin_types::HealResultItem> {
        self.unused()
    }

    async fn heal_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _version_id: &str,
        _options: admin_types::HealOpts,
    ) -> (admin_types::HealResultItem, Option<Error>) {
        self.unused()
    }

    async fn heal_objects(
        &self,
        _ctx: &Ctx,
        _scope: BucketPrefix<'_>,
        _options: admin_types::HealOpts,
        _f: HealObjectFn,
    ) -> Result<()> {
        self.unused()
    }

    async fn check_abandoned_parts(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: admin_types::HealOpts,
    ) -> Result<()> {
        self.unused()
    }

    async fn health(&self, _ctx: &Ctx, _options: HealthOptions) -> HealthResult {
        self.unused()
    }

    async fn put_object_metadata(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        self.unused()
    }

    async fn decom_tiered_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _file_info: FileInfo,
        _options: ObjectOptions,
    ) -> Result<()> {
        self.unused()
    }

    async fn put_object_tags(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _tags: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        self.unused()
    }

    async fn get_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<Option<tags::Tags>> {
        self.unused()
    }

    async fn delete_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        self.unused()
    }
}

struct BatchLock;

#[async_trait]
impl RWLocker for BatchLock {
    async fn get_lock(&self, ctx: &Ctx, _: &DynamicTimeout) -> Result<LockContext> {
        if let Some(reason) = ctx.err() {
            return Err(reason.into());
        }
        Ok(LockContext { ctx: ctx.child(), cancel: None })
    }

    fn unlock_exclusive(&self, lock: LockContext) {
        lock.context().cancel();
    }

    async fn get_r_lock(&self, _: &Ctx, _: &DynamicTimeout) -> Result<LockContext> {
        panic!("scanner leadership requires an exclusive lock")
    }

    fn r_unlock(&self, _: LockContext) {
        panic!("scanner leadership requires an exclusive lock")
    }
}

// The FileInfo a walk of the meta volumes hands the filter of its caller for one listed object.
fn walked_info(item: &ObjectInfo) -> FileInfo {
    FileInfo {
        name: item.name.clone(),
        version_id: item.version_id.clone(),
        is_latest: item.is_latest,
        deleted: item.delete_marker,
        mod_time: item.mod_time,
        metadata: item.user_defined.clone(),
        ..Default::default()
    }
}
