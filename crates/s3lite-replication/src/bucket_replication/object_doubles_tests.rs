//! The object layer the replication tests read their source objects from: the versions it reports,
//! the bodies it hands over, and which of them it refuses.
use crate::admin_types;
use crate::internal::bucket::bandwidth;
use crate::{AppState, BucketTargetsHandle, BucketVersioningHandle, BucketVersioningQueries, new_bucket_target_sys};
use crate::s3_client::pkg::tags;
use anyhow::{Error, Result};
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::object_api_interface::{BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::{BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs, ListVersionsArgs, ObjectLayer, ObjectRef, PartsPage, PartRef, ReadRequest, UploadRef};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MethodNotAllowed, MultipartInfo, NewMultipartUploadResult, ObjectInfo, ObjectNotFound, PartInfo, StorageInfo, StorageError, VersionNotFound, with_object_info};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};

/// The source side of a replication: the stored versions, their bodies, and the refusals a test asks for.
#[derive(Default)]
pub(super) struct SourceObjects {
    /// The metadata of each stored object, by object name.
    pub(super) objects: Mutex<HashMap<String, ObjectInfo>>,
    /// The body of each stored object, by object name.
    pub(super) documents: Mutex<HashMap<String, Vec<u8>>>,
    /// Every read of a version, as `bucket|object|version`.
    pub(super) reads: Mutex<Vec<String>>,
    /// Every metadata lookup, as `bucket|object|version`.
    pub(super) lookups: Mutex<Vec<String>>,
    /// Every body this node sent to a target: bucket, object, length.
    pub(super) uploads: Mutex<Vec<(String, String, usize)>>,
    /// The body of every object this node wrote, by object name.
    pub(super) written: Mutex<HashMap<String, Vec<u8>>>,
    /// Every object whose replication status this node wrote back.
    pub(super) metadata_writes: Mutex<Vec<(String, String)>>,
    /// Every delete this node performed: bucket, object, version.
    pub(super) deletes: Mutex<Vec<(String, String, String)>>,
    pub(super) unreadable: Mutex<HashSet<String>>,
    /// The objects whose volume is gone: reading them fails with the storage error of a missing volume.
    pub(super) missing_volumes: Mutex<HashSet<String>>,
    pub(super) missing_versions: Mutex<HashSet<String>>,
    /// The objects whose versioning is suspended: a read of their version is refused, not answered.
    pub(super) suspended_versions: Mutex<HashSet<String>>,
    /// The objects whose version is refused with the delete marker the source still holds: a 405 that carries it.
    pub(super) refused_markers: Mutex<HashSet<String>>,
    pub(super) refused_uploads: Mutex<HashSet<String>>,
    pub(super) refused_metadata: Mutex<HashSet<String>>,
    pub(super) refused_deletes: Mutex<HashSet<String>>,
    /// The objects whose version the source no longer holds: the delete is refused because the version is gone.
    pub(super) gone_deletes: Mutex<HashSet<String>>,
    /// Set once the reader of a version was closed, which is how a replication ends its read.
    pub(super) closed: Arc<std::sync::atomic::AtomicBool>,
    /// The versions the walk of each bucket hands out, in listing order.
    pub(super) walk_versions: Mutex<HashMap<String, Vec<ObjectInfo>>>,
    /// The buckets whose walk cannot be listed at all.
    pub(super) walk_failing: Mutex<HashSet<String>>,
    /// The buckets whose walk stops with an error after the versions it did hand out.
    pub(super) walk_errors: Mutex<HashSet<String>>,
    /// The buckets whose walk cancels the run and keeps the listing open.
    pub(super) walk_stalls: Mutex<HashSet<String>>,
    /// The objects whose version the source holds but never finishes reading: the read waits until the run ends.
    pub(super) stalled_reads: Mutex<HashSet<String>>,
    /// The listing tells the test once it has handed out this many versions; the gate is used up by the first walk.
    pub(super) walk_gate: Mutex<Option<(usize, tokio::sync::oneshot::Sender<()>)>>,
    /// Every listing this node was asked for, as `bucket|prefix`.
    pub(super) walks: Mutex<Vec<String>>,
}

impl SourceObjects {
    fn unused(&self) -> ! {
        panic!("replication called an unrelated object-layer operation")
    }

    /// The versions a walk of `bucket` hands out, in the order the listing yields them.
    pub(super) fn walk_over(&self, bucket: &str, versions: Vec<ObjectInfo>) {
        self.walk_versions.lock().unwrap().insert(bucket.to_string(), versions);
    }

    /// The listing tells the test once it has handed out `at` versions: the moment the reader of the listing
    /// holds everything it can hold and is itself waiting for the next one.
    pub(super) fn walk_gate(&self, at: usize) -> tokio::sync::oneshot::Receiver<()> {
        let (sent, told) = tokio::sync::oneshot::channel();
        *self.walk_gate.lock().unwrap() = Some((at, sent));
        told
    }

    /// Stores one version with its body.
    pub(super) fn store(&self, info: ObjectInfo, body: &[u8]) {
        let name = info.name.clone();
        self.objects.lock().unwrap().insert(name.clone(), info);
        self.documents.lock().unwrap().insert(name, body.to_vec());
    }

    /// The body last written under `object`, which is how a test reads back a document this node saved.
    pub(super) fn body_of(&self, object: &str) -> Option<Vec<u8>> {
        self.written.lock().unwrap().get(object).cloned()
    }

    fn info_of(&self, object: &str) -> Result<ObjectInfo> {
        self.objects.lock().unwrap().get(object).cloned().ok_or_else(|| ObjectNotFound { bucket: "source-bucket".into(), object: object.into(), ..Default::default() }.into())
    }
}

#[async_trait]
impl ObjectLayer for SourceObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        static SYS_DIRS: LazyLock<SysDirs> = LazyLock::new(SysDirs::standard);
        &SYS_DIRS
    }

    fn new_ns_lock(&self, _bucket: &str, _objects: &[&str]) -> Arc<dyn RWLocker> {
        Arc::new(SourceLock)
    }

    fn new_object_ns_lock(&self, _bucket: &str, _object: &str) -> Arc<dyn RWLocker> {
        Arc::new(SourceLock)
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

    async fn get_bucket_info(&self, _ctx: &Ctx, _bucket: &str, _options: BucketOptions) -> Result<BucketInfo> {
        self.unused()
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
        ctx: &Ctx,
        scope: BucketPrefix<'_>,
        results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        _options: WalkOptions,
    ) -> Result<()> {
        self.walks.lock().unwrap().push(format!("{}|{}", scope.bucket, scope.prefix));
        if self.walk_failing.lock().unwrap().contains(scope.bucket) {
            return Err(anyhow::anyhow!("the listing of {} cannot be read", scope.bucket));
        }
        let versions: Vec<ObjectInfo> = self.walk_versions.lock().unwrap().get(scope.bucket).map(|held| held.iter().filter(|info| info.name.starts_with(scope.prefix)).cloned().collect()).unwrap_or_default();
        let stopped = self.walk_errors.lock().unwrap().contains(scope.bucket).then(|| anyhow::anyhow!("the listing of {} stopped", scope.bucket));
        if self.walk_stalls.lock().unwrap().contains(scope.bucket) {
            let ctx = ctx.clone();
            tokio::spawn(async move {
                // The run is canceled while the object layer is still listing the bucket.
                ctx.cancel();
                let _listing_open = results;
                std::future::pending::<()>().await;
            });
            return Ok(());
        }
        let mut gate = self.walk_gate.lock().unwrap().take();
        let mut handed_out = 0usize;
        tokio::spawn(async move {
            for info in versions {
                if results.send(ItemOrErr { item: info, err: None }).await.is_err() {
                    return;
                }
                handed_out += 1;
                if let Some((at, told)) = gate.take() {
                    if handed_out >= at {
                        let _ = told.send(());
                    } else {
                        gate = Some((at, told));
                    }
                }
            }
            if let Some(error) = stopped {
                let _ = results.send(ItemOrErr { item: ObjectInfo::default(), err: Some(error) }).await;
            }
        });
        Ok(())
    }

    async fn get_object_n_info(
        &self,
        ctx: &Ctx,
        object: ObjectRef<'_>,
        _request: ReadRequest,
        options: ObjectOptions,
    ) -> Result<GetObjectReader> {
        self.reads.lock().unwrap().push(format!("{}|{}|{}", object.bucket, object.object, options.version_id));
        if self.stalled_reads.lock().unwrap().contains(object.object) {
            // The version is here and is being read, but the read never comes to an end on its own.
            ctx.cancelled().await;
            return Err(anyhow::anyhow!("the read of {} ended with the run", object.object));
        }
        if self.unreadable.lock().unwrap().contains(object.object) {
            return Err(anyhow::anyhow!("the source version cannot be read"));
        }
        if self.missing_versions.lock().unwrap().contains(object.object) {
            return Err(VersionNotFound { bucket: object.bucket.into(), object: object.object.into(), version_id: options.version_id.clone(), ..Default::default() }.into());
        }
        if self.missing_volumes.lock().unwrap().contains(object.object) {
            return Err(StorageError::VolumeNotFound.into());
        }
        let info = self.info_of(object.object)?;
        let body = self.documents.lock().unwrap().get(object.object).cloned().unwrap_or_default();
        let closed = self.closed.clone();
        Ok(GetObjectReader {
            reader: Box::new(std::io::Cursor::new(body)),
            obj_info: info,
            clean_up_fns: vec![Box::new(move || { closed.store(true, std::sync::atomic::Ordering::SeqCst); })],
            once: std::sync::Once::new(),
        })
    }

    async fn get_object_info(&self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions)
        -> Result<ObjectInfo> {
        self.lookups.lock().unwrap().push(format!("{}|{}|{}", bucket, object, options.version_id));
        if self.missing_versions.lock().unwrap().contains(object) {
            return Err(VersionNotFound { bucket: bucket.into(), object: object.into(), version_id: options.version_id.clone(), ..Default::default() }.into());
        }
        if self.suspended_versions.lock().unwrap().contains(object) {
            return Err(MethodNotAllowed { bucket: bucket.into(), object: object.into(), ..Default::default() }.into());
        }
        if self.refused_markers.lock().unwrap().contains(object) {
            let marker = self.objects.lock().unwrap().get(object).cloned().expect("a refused marker is still held by the source");
            return Err(with_object_info(marker, MethodNotAllowed { bucket: bucket.into(), object: object.into(), ..Default::default() }.into()));
        }
        if self.unreadable.lock().unwrap().contains(object) {
            return Err(anyhow::anyhow!("the metadata of the object cannot be read"));
        }
        self.info_of(object)
    }

    async fn put_object(
        &self,
        _ctx: &Ctx,
        object: ObjectRef<'_>,
        data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        let mut body = Vec::new();
        let mut reader = data.reader.as_ref().expect("the reader of the object body").as_ref();
        std::io::Read::read_to_end(&mut reader, &mut body)?;
        self.uploads.lock().unwrap().push((object.bucket.into(), object.object.into(), body.len()));
        if self.refused_uploads.lock().unwrap().contains(object.object) {
            return Err(anyhow::anyhow!("the target refused the upload"));
        }
        self.written.lock().unwrap().insert(object.object.into(), body.clone());
        Ok(ObjectInfo { bucket: object.bucket.into(), name: object.object.into(), size: body.len() as i64, ..Default::default() })
    }

    async fn copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<ObjectInfo> {
        self.unused()
    }

    async fn delete_object(
        &self, _ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        self.deletes.lock().unwrap().push((bucket.into(), object.into(), options.version_id.clone()));
        if self.refused_deletes.lock().unwrap().contains(object) {
            return Err(MethodNotAllowed { bucket: bucket.into(), object: object.into(), ..Default::default() }.into());
        }
        if self.gone_deletes.lock().unwrap().contains(object) {
            return Err(VersionNotFound { bucket: bucket.into(), object: object.into(), version_id: options.version_id.clone(), ..Default::default() }.into());
        }
        self.info_of(object)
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
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<NewMultipartUploadResult> {
        self.unused()
    }

    async fn copy_object_part(&self, _ctx: &Ctx, _spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        self.unused()
    }

    async fn put_object_part(
        &self,
        _ctx: &Ctx,
        _part: PartRef<'_>,
        _data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<PartInfo> {
        self.unused()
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

    async fn abort_multipart_upload(&self, _ctx: &Ctx, _upload: UploadRef<'_>, _options: ObjectOptions) -> Result<()> {
        self.unused()
    }

    async fn complete_multipart_upload(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _uploaded_parts: Vec<CompletePart>,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        self.unused()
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
        bucket: &str,
        object: &str,
        mut options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        self.metadata_writes.lock().unwrap().push((bucket.into(), object.into()));
        if self.refused_metadata.lock().unwrap().contains(object) {
            return Err(anyhow::anyhow!("the source status cannot be written"));
        }
        let mut info = self.info_of(object)?;
        // The stored metadata goes through the callback of the caller and what it returns is what
        // is written, exactly as ErasureObjects::update_metadata_locked does.
        if let Some(eval) = options.eval_metadata_fn.take() {
            let (updated, _, error) = eval(info, None).await;
            if let Some(error) = error {
                return Err(error);
            }
            info = updated;
            self.objects.lock().unwrap().insert(object.to_string(), info.clone());
        }
        Ok(info)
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

/// A lock that is always granted, so that a replication path needing one is not blocked by the double.
struct SourceLock;

#[async_trait]
impl RWLocker for SourceLock {
    async fn get_lock(&self, ctx: &Ctx, _: &DynamicTimeout) -> Result<LockContext> {
        if let Some(reason) = ctx.err() {
            return Err(reason.into());
        }
        Ok(LockContext { ctx: ctx.child(), cancel: None })
    }

    fn unlock_exclusive(&self, lock: LockContext) {
        lock.context().cancel();
    }

    async fn get_r_lock(&self, ctx: &Ctx, _: &DynamicTimeout) -> Result<LockContext> {
        if let Some(reason) = ctx.err() {
            return Err(reason.into());
        }
        Ok(LockContext { ctx: ctx.child(), cancel: None })
    }

    fn r_unlock(&self, lock: LockContext) {
        lock.context().cancel();
    }
}

/// A bucket whose every prefix is versioned: the version a replication reads is a real one, never the null version.
pub(super) struct VersionedPrefix;

s3lite_service_core::impl_hub_any!(VersionedPrefix);

#[async_trait]
impl BucketVersioningQueries for VersionedPrefix {
    async fn enabled(&self, _: &str) -> bool {
        true
    }

    async fn prefix_enabled(&self, _: &str, _: &str) -> bool {
        true
    }

    async fn suspended(&self, _: &str) -> bool {
        false
    }

    async fn prefix_suspended(&self, _: &str, _: &str) -> bool {
        false
    }

    async fn get_value(&self, _: &str) -> Result<s3lite_service_core::internal::bucket::versioning::Versioning> {
        unreachable!("replication asks the versioning of a prefix")
    }
}

/// The process state a replication reads: the bandwidth monitor of the node, the registry of the remote targets,
/// and a versioning system that says the source prefix is versioned.
pub(super) fn with_replication_state(app: &'static AppState) -> Arc<crate::bucket_targets::BucketTargetSys> {
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(VersionedPrefix) as Arc<dyn BucketVersioningHandle>));
    app.repl.bucket_monitor.svc_set(Some(bandwidth::new_monitor(Ctx::background().to_token(), 1)));
    let targets = new_bucket_target_sys(Ctx::background(), app);
    app.repl.bucket_target_sys.svc_set(Some(targets.clone() as Arc<dyn BucketTargetsHandle>));
    targets
}
