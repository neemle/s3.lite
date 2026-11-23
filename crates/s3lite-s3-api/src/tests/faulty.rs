//! An object layer that does what the real one does until a call is told to fail: the operations are driven through it to take
//! the error branch behind every call they make to the storage. `fail("put_object")` makes every call of that method fail,
//! `fail_after("put_object", 1)` lets one call pass first, and `sweep` runs a request once for each storage call it makes
//! with that one call failing.
use super::Reply;
use anyhow::{anyhow, Error, Result};
use async_trait::async_trait;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::object_api_interface::{DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs,
    ListVersionsArgs, ObjectLayer, ObjectRef, PartRef, PartsPage, ReadRequest, UploadRef,
};
use s3lite_s3client::pkg::tags;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo,
    ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo, NewMultipartUploadResult,
    ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::cmd::data_usage_utils::DataUsageInfo;
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use base64::Engine as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::admin_types;
use s3lite_services::cmd::AppState;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

pub(crate) struct FaultyObjects {
    inner: Arc<dyn ObjectLayer>,
    /// The calls still to pass for each method that fails after them.
    failing: Mutex<HashMap<&'static str, usize>>,
    /// The calls of a method that fail with an error of the test's own making.
    custom: Mutex<HashMap<&'static str, Arc<dyn Fn() -> Error + Send + Sync>>>,
    /// The number of versions the layer reports for the object a write made (0: what it knows, which is none).
    versions: AtomicUsize,
    /// The number of calls so far (of the methods that can fail) and the number of the one call that fails.
    calls: AtomicUsize,
    nth: AtomicUsize,
}

impl FaultyObjects {
    /// Puts a faulty layer over the object layer of the server; the operations see it from the next call on.
    pub(crate) fn install(state: &'static AppState) -> Arc<FaultyObjects> {
        let inner = state.infra.object_layer().expect("object layer");
        let faulty = Arc::new(FaultyObjects { inner, failing: Mutex::new(HashMap::new()), custom: Mutex::new(HashMap::new()), versions: AtomicUsize::new(0), calls: AtomicUsize::new(0), nth: AtomicUsize::new(usize::MAX) });
        *state.infra.objects.write() = Some(faulty.clone());
        faulty
    }

    /// Every call of the method fails from now on.
    pub(crate) fn fail(&self, method: &'static str) {
        self.fail_after(method, 0);
    }

    /// The method passes the given number of calls, then fails.
    pub(crate) fn fail_after(&self, method: &'static str, passes: usize) {
        self.failing.lock().insert(method, passes);
    }

    /// Every call of the method fails with the error `make` builds.
    pub(crate) fn fail_with(&self, method: &'static str, make: impl Fn() -> Error + Send + Sync + 'static) {
        self.custom.lock().insert(method, Arc::new(make));
    }

    /// From now on the objects that a put, a copy or a completed upload answers with are said to have this many versions.
    pub(crate) fn report_versions(&self, versions: usize) {
        self.versions.store(versions, Ordering::SeqCst);
    }

    fn counted(&self, mut written: ObjectInfo) -> ObjectInfo {
        let versions = self.versions.load(Ordering::SeqCst);
        if versions > 0 {
            written.num_versions = versions as i32;
        }
        written
    }

    /// The method works again.
    pub(crate) fn heal(&self, method: &'static str) {
        self.failing.lock().remove(method);
        self.custom.lock().remove(method);
    }

    /// The call of the given number (counted from now on, all methods together) fails, the others pass.
    pub(crate) fn fail_nth(&self, nth: usize) {
        self.calls.store(0, Ordering::SeqCst);
        self.nth.store(nth, Ordering::SeqCst);
    }

    /// Runs the request once for each storage call it makes, with that storage call failing, and gives the reply of each run.
    /// `set_up` runs before each of them (its storage calls do not fail).
    pub(crate) async fn sweep<S, SetUp, F, Fut>(&self, mut set_up: S, mut call: F) -> Vec<Reply>
    where
        S: FnMut() -> SetUp,
        SetUp: std::future::Future<Output = ()>,
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Reply>,
    {
        let mut replies = Vec::new();
        for nth in 0.. {
            self.fail_nth(usize::MAX);
            set_up().await;
            self.fail_nth(nth);
            let reply = call().await;
            if self.calls.load(Ordering::SeqCst) <= nth {
                break;
            }
            replies.push(reply);
        }
        self.fail_nth(usize::MAX);
        replies
    }

    /// The error the call of `method` fails with, if it is to fail. The calls that count for `fail_nth` are the ones a request
    /// makes (its context carries the request), so the workers of the background do not move the number.
    fn injected(&self, ctx: &Ctx, method: &'static str) -> Option<Error> {
        if !s3lite_services::internal::logger::request_info(ctx).request_id.is_empty() {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            if call == self.nth.load(Ordering::SeqCst) {
                return Some(anyhow!("injected failure of call {call}: {method}"));
            }
        }
        if let Some(make) = self.custom.lock().get(method) {
            return Some(make());
        }
        let mut failing = self.failing.lock();
        let passes = failing.get_mut(method)?;
        if *passes > 0 {
            *passes -= 1;
            return None;
        }
        Some(anyhow!("injected failure of {method}"))
    }
}

#[async_trait]
impl ObjectLayer for FaultyObjects {
    fn as_any(&self) -> &dyn std::any::Any {
        self.inner.as_any()
    }
    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        self.inner.sys_dirs()
    }
    fn new_ns_lock(&self, bucket: &str, objects: &[&str]) -> Arc<dyn RWLocker> {
        self.inner.new_ns_lock(bucket, objects)
    }
    fn new_object_ns_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        self.inner.new_object_ns_lock(bucket, object)
    }
    async fn lock_objects(&self, ctx: &Ctx, reqs: &[ObjectLockRequest]) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        if let Some(error) = self.injected(ctx, "lock_objects") {
            return Err(error);
        }
        self.inner.lock_objects(ctx, reqs).await
    }
    async fn prepare_copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        if let Some(error) = self.injected(ctx, "prepare_copy_object") {
            return Err(error);
        }
        self.inner.prepare_copy_object(ctx, spec).await
    }
    async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        self.inner.shutdown(ctx).await
    }
    async fn ns_scanner(&self, ctx: &Ctx, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, want_cycle: u32, scan_mode: admin_types::HealScanMode) -> Result<()> {
        self.inner.ns_scanner(ctx, updates, want_cycle, scan_mode).await
    }
    fn backend_info(&self) -> admin_types::BackendInfo {
        self.inner.backend_info()
    }
    fn legacy(&self) -> bool {
        self.inner.legacy()
    }
    async fn storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        self.inner.storage_info(ctx, metrics).await
    }
    async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        self.inner.local_storage_info(ctx, metrics).await
    }
    async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        if let Some(error) = self.injected(ctx, "make_bucket") {
            return Err(error);
        }
        self.inner.make_bucket(ctx, bucket, options).await
    }
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        if let Some(error) = self.injected(ctx, "get_bucket_info") {
            return Err(error);
        }
        self.inner.get_bucket_info(ctx, bucket, options).await
    }
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        if let Some(error) = self.injected(ctx, "list_buckets") {
            return Err(error);
        }
        self.inner.list_buckets(ctx, options).await
    }
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        if let Some(error) = self.injected(ctx, "delete_bucket") {
            return Err(error);
        }
        self.inner.delete_bucket(ctx, bucket, options).await
    }
    async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        if let Some(error) = self.injected(ctx, "list_objects") {
            return Err(error);
        }
        self.inner.list_objects(ctx, args).await
    }
    async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        if let Some(error) = self.injected(ctx, "list_objects_v2") {
            return Err(error);
        }
        self.inner.list_objects_v2(ctx, args).await
    }
    async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        if let Some(error) = self.injected(ctx, "list_object_versions") {
            return Err(error);
        }
        self.inner.list_object_versions(ctx, args).await
    }
    async fn walk(&self, ctx: &Ctx, scope: BucketPrefix<'_>, results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>, options: WalkOptions) -> Result<()> {
        if let Some(error) = self.injected(ctx, "walk") {
            return Err(error);
        }
        self.inner.walk(ctx, scope, results, options).await
    }
    async fn get_object_n_info(&self, ctx: &Ctx, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader> {
        if let Some(error) = self.injected(ctx, "get_object_n_info") {
            return Err(error);
        }
        ObjectLayer::get_object_n_info(&*self.inner, ctx, object, request, options).await
    }
    async fn get_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "get_object_info") {
            return Err(error);
        }
        self.inner.get_object_info(ctx, bucket, object, options).await
    }
    async fn put_object(&self, ctx: &Ctx, object: ObjectRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "put_object") {
            return Err(error);
        }
        ObjectLayer::put_object(&*self.inner, ctx, object, data, options).await.map(|written| self.counted(written))
    }
    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "copy_object") {
            return Err(error);
        }
        self.inner.copy_object(ctx, spec).await.map(|written| self.counted(written))
    }
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "delete_object") {
            return Err(error);
        }
        ObjectLayer::delete_object(&*self.inner, ctx, bucket, object, options).await
    }
    async fn delete_objects(&self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        if let Some(error) = self.injected(ctx, "delete_objects") {
            let failed = objects.iter().map(|_| Some(anyhow!("{error}"))).collect();
            return (vec![DeletedObject::default(); objects.len()], failed);
        }
        self.inner.delete_objects(ctx, bucket, objects, options).await
    }
    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        if let Some(error) = self.injected(ctx, "transition_object") {
            return Err(error);
        }
        self.inner.transition_object(ctx, bucket, object, options).await
    }
    async fn restore_transitioned_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        if let Some(error) = self.injected(ctx, "restore_transitioned_object") {
            return Err(error);
        }
        self.inner.restore_transitioned_object(ctx, bucket, object, options).await
    }
    async fn restore_request(&self, ctx: &Ctx, object: ObjectRef<'_>, options: ObjectOptions, target: ObjectInfo) -> Result<RestoreRequestStatus> {
        if let Some(error) = self.injected(ctx, "restore_request") {
            return Err(error);
        }
        self.inner.restore_request(ctx, object, options, target).await
    }
    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        if let Some(error) = self.injected(ctx, "list_multipart_uploads") {
            return Err(error);
        }
        self.inner.list_multipart_uploads(ctx, args).await
    }
    async fn new_multipart_upload(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult> {
        if let Some(error) = self.injected(ctx, "new_multipart_upload") {
            return Err(error);
        }
        self.inner.new_multipart_upload(ctx, bucket, object, options).await
    }
    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        if let Some(error) = self.injected(ctx, "copy_object_part") {
            return Err(error);
        }
        self.inner.copy_object_part(ctx, spec).await
    }
    async fn put_object_part(&self, ctx: &Ctx, part: PartRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<PartInfo> {
        if let Some(error) = self.injected(ctx, "put_object_part") {
            return Err(error);
        }
        self.inner.put_object_part(ctx, part, data, options).await
    }
    async fn get_multipart_info(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<MultipartInfo> {
        if let Some(error) = self.injected(ctx, "get_multipart_info") {
            return Err(error);
        }
        self.inner.get_multipart_info(ctx, upload, options).await
    }
    async fn list_object_parts(&self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo> {
        if let Some(error) = self.injected(ctx, "list_object_parts") {
            return Err(error);
        }
        self.inner.list_object_parts(ctx, upload, page, options).await
    }
    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        if let Some(error) = self.injected(ctx, "abort_multipart_upload") {
            return Err(error);
        }
        self.inner.abort_multipart_upload(ctx, upload, options).await
    }
    async fn complete_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "complete_multipart_upload") {
            return Err(error);
        }
        self.inner.complete_multipart_upload(ctx, upload, uploaded_parts, options).await.map(|written| self.counted(written))
    }
    fn get_disks(&self, pool_idx: i32, set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        self.inner.get_disks(pool_idx, set_idx)
    }
    fn set_drive_counts(&self) -> Vec<i32> {
        self.inner.set_drive_counts()
    }
    async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        self.inner.heal_format(ctx, dry_run).await
    }
    async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        self.inner.heal_bucket(ctx, bucket, options).await
    }
    async fn heal_object(&self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        self.inner.heal_object(ctx, object, version_id, options).await
    }
    async fn heal_objects(&self, ctx: &Ctx, scope: BucketPrefix<'_>, options: admin_types::HealOpts, f: HealObjectFn) -> Result<()> {
        self.inner.heal_objects(ctx, scope, options, f).await
    }
    async fn check_abandoned_parts(&self, ctx: &Ctx, bucket: &str, object: &str, options: admin_types::HealOpts) -> Result<()> {
        self.inner.check_abandoned_parts(ctx, bucket, object, options).await
    }
    async fn health(&self, ctx: &Ctx, options: HealthOptions) -> HealthResult {
        self.inner.health(ctx, options).await
    }
    async fn put_object_metadata(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "put_object_metadata") {
            return Err(error);
        }
        self.inner.put_object_metadata(ctx, bucket, object, options).await
    }
    async fn decom_tiered_object(&self, ctx: &Ctx, object: ObjectRef<'_>, file_info: FileInfo, options: ObjectOptions) -> Result<()> {
        self.inner.decom_tiered_object(ctx, object, file_info, options).await
    }
    async fn put_object_tags(&self, ctx: &Ctx, object: ObjectRef<'_>, tags: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "put_object_tags") {
            return Err(error);
        }
        self.inner.put_object_tags(ctx, object, tags, options).await
    }
    async fn get_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<Option<s3lite_services::s3_client::pkg::tags::Tags>> {
        if let Some(error) = self.injected(ctx, "get_object_tags") {
            return Err(error);
        }
        self.inner.get_object_tags(ctx, bucket, object, options).await
    }
    async fn delete_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if let Some(error) = self.injected(ctx, "delete_object_tags") {
            return Err(error);
        }
        self.inner.delete_object_tags(ctx, bucket, object, options).await
    }
}
