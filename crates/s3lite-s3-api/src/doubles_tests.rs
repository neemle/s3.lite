//! The test doubles of this crate: an object layer that answers from a script and records what it was asked, so the
//! body of a handler can be driven by a unit test without a server, a disk or a network. The file name ends in
//! `_tests.rs`, which is the rule the coverage run uses to leave test code out of the numbers.
#![allow(clippy::too_many_arguments, unused_variables)]

use anyhow::{Error, Result, anyhow};
use async_trait::async_trait;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::object_api_interface::{BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs, ListVersionsArgs, ObjectLayer, ObjectRef, PartRef,
    PartsPage, ReadRequest, UploadRef,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::s3_client::pkg::tags;
use s3lite_http::internal::http::ConnMeta;
use s3lite_services::admin_types;
use s3lite_services::cmd::{AppState, BucketPolicyQueries, HubAny, PolicySysHandle};
use s3lite_services::pkg::policy;
use s3s::S3Request;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo,
    MultipartInfo, NewMultipartUploadResult, ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use std::sync::Arc;

/// The namespace lock of the double: it always grants the lock and records that it was asked.
#[derive(Default)]
pub(crate) struct ScriptLocker {
    pub(crate) calls: Mutex<Vec<String>>,
    /// When set, the lock is refused with this message instead of granted.
    pub(crate) refuse: Option<String>,
}

#[async_trait]
impl RWLocker for ScriptLocker {
    async fn get_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        self.calls.lock().push("get_lock".to_string());
        self.refuse.clone().map_or(Ok(LockContext::default()), |why| Err(anyhow!(why)))
    }
    fn unlock_exclusive(&self, lk_ctx: LockContext) {
        self.calls.lock().push("unlock_exclusive".to_string());
    }
    async fn get_r_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        self.calls.lock().push("get_r_lock".to_string());
        self.refuse.clone().map_or(Ok(LockContext::default()), |why| Err(anyhow!(why)))
    }
    fn r_unlock(&self, lk_ctx: LockContext) {
        self.calls.lock().push("r_unlock".to_string());
    }
}

/// An object layer that answers from the script below and records every call it received, in order.
///
/// A method that is not scripted answers with an error naming itself, so a test that reaches it learns at once which
/// part of the script it has to fill in; nothing here ever blocks or waits.
pub(crate) struct ScriptedObjects {
    pub(crate) calls: Mutex<Vec<String>>,
    pub(crate) locker: Arc<ScriptLocker>,
    /// The answer of `get_bucket_info`; `None` means the bucket is not there.
    pub(crate) bucket: Option<BucketInfo>,
    /// The answer of `get_object_info`; `None` means the object is not there.
    pub(crate) object: Option<ObjectInfo>,
    /// The answer of `list_buckets`.
    pub(crate) buckets: Vec<BucketInfo>,
    /// The answer of `list_objects`.
    pub(crate) listing: ListObjectsInfo,
    /// When set, the listing methods refuse with this message instead of answering their page.
    pub(crate) listing_fail: Option<String>,
    /// The answer of `list_objects_v2`.
    pub(crate) listing_v2: ListObjectsV2Info,
    /// The answer of `list_object_versions`.
    pub(crate) versions: ListObjectVersionsInfo,
    /// The answer of `list_multipart_uploads`.
    pub(crate) uploads: ListMultipartsInfo,
    /// The answer of `list_object_parts`.
    pub(crate) parts: ListPartsInfo,
    /// The answer of `get_multipart_info`.
    pub(crate) upload: MultipartInfo,
    /// The answer of `new_multipart_upload`.
    pub(crate) new_upload: NewMultipartUploadResult,
    /// The answer of `put_object_part` and `copy_object_part`.
    pub(crate) part: PartInfo,
    /// The answer of every method that stores something (put, copy, delete, complete, tags, metadata).
    pub(crate) written: ObjectInfo,
    /// The answer of `get_object_tags`.
    pub(crate) object_tags: Option<tags::Tags>,
    /// The answer of `health`.
    pub(crate) health: HealthResult,
    /// The answer of `storage_info` and `local_storage_info`.
    pub(crate) storage: StorageInfo,
    /// The answer of `backend_info`.
    pub(crate) backend: admin_types::BackendInfo,
    /// The answer of `set_drive_counts`.
    pub(crate) drive_counts: Vec<i32>,
    /// The answer of `delete_objects`.
    pub(crate) deleted: Vec<DeletedObject>,
}

impl Default for ScriptedObjects {
    fn default() -> Self {
        ScriptedObjects {
            calls: Mutex::new(Vec::new()),
            locker: Arc::new(ScriptLocker::default()),
            bucket: None,
            object: None,
            buckets: Vec::new(),
            listing: ListObjectsInfo::default(),
            listing_fail: None,
            listing_v2: ListObjectsV2Info::default(),
            versions: ListObjectVersionsInfo::default(),
            uploads: ListMultipartsInfo::default(),
            parts: ListPartsInfo::default(),
            upload: MultipartInfo::default(),
            new_upload: NewMultipartUploadResult::default(),
            part: PartInfo::default(),
            written: ObjectInfo::default(),
            object_tags: None,
            health: HealthResult::default(),
            storage: StorageInfo::default(),
            backend: admin_types::BackendInfo::default(),
            drive_counts: Vec::new(),
            deleted: Vec::new(),
        }
    }
}

impl ScriptedObjects {
    /// The names the layer was asked, in order, for the assertions of a test.
    pub(crate) fn asked(&self) -> Vec<String> {
        self.calls.lock().clone()
    }

    /// The error of a method the test did not script: it names the method, so the reason a handler stopped is readable.
    fn not_scripted(&self, method: &str) -> Error {
        self.calls.lock().push(format!("unscripted {method}"));
        anyhow!("not scripted: {method}")
    }
}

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
        Ok((LockContext::default(), Box::new(|| {})))
    }
    async fn prepare_copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        Err(self.not_scripted("prepare_copy_object"))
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
        Ok(())
    }
    async fn get_bucket_info(&self, ctx: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        self.calls.lock().push(format!("get_bucket_info {bucket}"));
        self.bucket.clone().ok_or_else(|| anyhow!("no such bucket: {bucket}"))
    }
    async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        self.calls.lock().push("list_buckets".to_string());
        Ok(self.buckets.clone())
    }
    async fn delete_bucket(&self, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
        self.calls.lock().push(format!("delete_bucket {bucket}"));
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
        Err(self.not_scripted("get_object_n_info"))
    }
    async fn get_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.calls.lock().push(format!("get_object_info {bucket} {object}"));
        self.object.clone().ok_or_else(|| anyhow!("no such object: {bucket}/{object}"))
    }
    async fn put_object(&self, ctx: &Ctx, object: ObjectRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        self.calls.lock().push(format!("put_object {}", object.object));
        Ok(self.written.clone())
    }
    async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        self.calls.lock().push("copy_object".to_string());
        Ok(self.written.clone())
    }
    async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.calls.lock().push(format!("delete_object {bucket} {object}"));
        Ok(self.written.clone())
    }
    async fn delete_objects(&self, ctx: &Ctx, bucket: &str, objects: Vec<ObjectToDelete>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        self.calls.lock().push(format!("delete_objects {bucket} {}", objects.len()));
        (self.deleted.clone(), Vec::new())
    }
    async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        self.calls.lock().push(format!("transition_object {bucket} {object}"));
        Ok(())
    }
    async fn restore_transitioned_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        self.calls.lock().push(format!("restore_transitioned_object {bucket} {object}"));
        Ok(())
    }
    async fn restore_request(&self, ctx: &Ctx, object: ObjectRef<'_>, options: ObjectOptions, target: ObjectInfo) -> Result<RestoreRequestStatus> {
        self.calls.lock().push(format!("restore_request {}", object.object));
        Ok(RestoreRequestStatus { obj_info: self.written.clone(), ..Default::default() })
    }
    async fn list_multipart_uploads(&self, ctx: &Ctx, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        self.calls.lock().push(format!("list_multipart_uploads {}", args.bucket));
        self.listing_fail.as_ref().map_or(Ok(self.uploads.clone()), |why| Err(anyhow!(why.clone())))
    }
    async fn new_multipart_upload(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult> {
        self.calls.lock().push(format!("new_multipart_upload {bucket} {object}"));
        Ok(self.new_upload.clone())
    }
    async fn copy_object_part(&self, ctx: &Ctx, spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        self.calls.lock().push("copy_object_part".to_string());
        Ok(self.part.clone())
    }
    async fn put_object_part(&self, ctx: &Ctx, part: PartRef<'_>, data: PutObjReader, options: ObjectOptions) -> Result<PartInfo> {
        self.calls.lock().push(format!("put_object_part {} {}", part.upload.upload_id, part.part_id));
        Ok(self.part.clone())
    }
    async fn get_multipart_info(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<MultipartInfo> {
        self.calls.lock().push(format!("get_multipart_info {}", upload.upload_id));
        Ok(self.upload.clone())
    }
    async fn list_object_parts(&self, ctx: &Ctx, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo> {
        self.calls.lock().push(format!("list_object_parts {}", upload.upload_id));
        self.listing_fail.as_ref().map_or(Ok(self.parts.clone()), |why| Err(anyhow!(why.clone())))
    }
    async fn abort_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, options: ObjectOptions) -> Result<()> {
        self.calls.lock().push(format!("abort_multipart_upload {}", upload.upload_id));
        Ok(())
    }
    async fn complete_multipart_upload(&self, ctx: &Ctx, upload: UploadRef<'_>, uploaded_parts: Vec<CompletePart>, options: ObjectOptions) -> Result<ObjectInfo> {
        self.calls.lock().push(format!("complete_multipart_upload {} {}", upload.upload_id, uploaded_parts.len()));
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
        Ok(self.written.clone())
    }
    async fn decom_tiered_object(&self, ctx: &Ctx, object: ObjectRef<'_>, file_info: FileInfo, options: ObjectOptions) -> Result<()> {
        self.calls.lock().push(format!("decom_tiered_object {}", object.object));
        Ok(())
    }
    async fn put_object_tags(&self, ctx: &Ctx, object: ObjectRef<'_>, tags: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.calls.lock().push(format!("put_object_tags {} {tags}", object.object));
        Ok(self.written.clone())
    }
    async fn get_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<Option<tags::Tags>> {
        self.calls.lock().push(format!("get_object_tags {bucket} {object}"));
        Ok(self.object_tags.clone())
    }
    async fn delete_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.calls.lock().push(format!("delete_object_tags {bucket} {object}"));
        Ok(self.written.clone())
    }
}

/// The bucket policy system of the double. The caller a test builds carries no credential, so every access check a
/// handler makes inside its body is answered by the bucket policy of the process state: this answers it with one
/// verdict and records the action it was asked about, so an authorized handler can be driven without the IAM system.
pub(crate) struct ScriptPolicy {
    pub(crate) calls: Mutex<Vec<String>>,
    /// The verdict every access check gets.
    pub(crate) allow: bool,
}

impl Default for ScriptPolicy {
    fn default() -> Self {
        ScriptPolicy { calls: Mutex::new(Vec::new()), allow: true }
    }
}

impl HubAny for ScriptPolicy {
    fn hub_as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn hub_into_any_arc(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> {
        self
    }
}

#[async_trait]
impl BucketPolicyQueries for ScriptPolicy {
    async fn get_value(&self, bucket: &str) -> Result<Arc<policy::BucketPolicy>> {
        self.calls.lock().push(format!("get_value {bucket}"));
        Err(anyhow!("not scripted: bucket policy"))
    }
    async fn is_allowed(&self, args: policy::BucketPolicyArgs) -> bool {
        self.calls.lock().push(format!("is_allowed {} {}", args.action, args.bucket_name));
        self.allow
    }
}

/// The request of a handler whose access checks are allowed: the common case, the one every handler test of this crate uses.
pub(crate) fn request<T>(
    api: &str,
    target: (&str, &str),
    method: http::Method,
    uri: &str,
    headers: http::HeaderMap,
    input: T,
    script: ScriptedObjects,
) -> (S3Request<T>, Arc<ScriptedObjects>) {
    request_with_policy(api, target, method, uri, headers, input, script, ScriptPolicy::default())
}

/// The same request with a chosen verdict for the access checks a handler makes inside its body. The test keeps the
/// `ScriptPolicy` it passes here, so it can read the actions the handler asked about.
pub(crate) fn request_with_policy<T>(
    api: &str,
    target: (&str, &str),
    method: http::Method,
    uri: &str,
    headers: http::HeaderMap,
    input: T,
    script: ScriptedObjects,
    access: ScriptPolicy,
) -> (S3Request<T>, Arc<ScriptedObjects>) {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let objects = Arc::new(script);
    state.infra.objects.svc_set(Some(objects.clone() as Arc<dyn ObjectLayer>));
    let access = Arc::new(access);
    state.buckets.policy_sys.svc_set(Some(access as Arc<dyn PolicySysHandle>));
    let uri: http::Uri = uri.parse().expect("a test uri");
    let head = Arc::new(crate::ctx::head_of(&method, &uri, &headers, &ConnMeta::detached()));
    let ctx = crate::ctx::new_ctx(state.host_ports(), state.host_ports(), api, target, &head, Some("req-9".to_string()));
    let mut extensions = http::Extensions::new();
    extensions.insert(crate::ctx::Prepared { ctx, head, state, host: state.host_ports() });
    (S3Request { input, method, uri, headers, extensions, credentials: None, region: None, service: None, trailing_headers: None }, objects)
}

/// The headers of a request as the server hands them to the handler.
pub(crate) fn headers(pairs: &[(&str, &str)]) -> http::HeaderMap {
    let mut map = http::HeaderMap::new();
    for (name, value) in pairs {
        map.insert(http::HeaderName::from_bytes(name.as_bytes()).expect("a valid header name"), http::HeaderValue::from_str(value).expect("a valid header value"));
    }
    map
}