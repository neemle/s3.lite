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
use s3lite_services::cmd::{
    AppState, BucketConfigChange, BucketConfigDocuments, BucketConfigRules, BucketConfigUpdates, BucketMetadata, BucketMetadataHandle,
    BucketMetadataRegistry, BucketMetadataRefresh, BucketMetadataStore, BucketMetadataUpdate, BucketObjectLockHandle, BucketObjectLockQueries,
    BucketPolicyQueries, BucketReplicationSources, BucketVersioningHandle, BucketVersioningQueries, ConfigError, EventArgs, EventNotifierHandle, ExpiryOpMsg,
    ExpiryState, ExpiryStats, HubAny, IlmSlots, NotificationRules, NotificationTargets, PolicySysHandle, new_lifecycle_sys_over, new_tier_config_mgr,
};
use s3lite_services::internal::bucket::{cors, encryption, lifecycle, replication, versioning};
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::config::dns;
use s3lite_services::internal::event;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    BucketExists, BucketNotEmpty, BucketObjectLockConfigNotFound, BucketReplicationConfigNotFound, BucketSSEConfigNotFound,
    HTTPRangeSpecMethods, ObjectNotFound, PreConditionFailed,
};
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

#[derive(Default)]
pub(crate) struct ScriptDns {
    pub(crate) lookups: Mutex<Vec<String>>,
    pub(crate) lookup_error: Mutex<Option<Error>>,
}

#[async_trait]
impl dns::Store for ScriptDns {
    async fn put(&self, _: &str) -> Result<()> { unreachable!("the request only reads DNS") }

    async fn get_value(&self, bucket: &str) -> Result<Vec<dns::SrvRecord>> {
        self.lookups.lock().push(bucket.into());
        self.lookup_error.lock().take().map_or_else(|| Ok(Vec::new()), Err)
    }

    async fn delete(&self, _: &str) -> Result<()> { unreachable!("the request only reads DNS") }
    async fn list_all(&self) -> Result<std::collections::HashMap<String, Vec<dns::SrvRecord>>> {
        unreachable!("the request only reads one bucket")
    }
    async fn delete_record(&self, _: dns::SrvRecord) -> Result<()> { unreachable!("the request only reads DNS") }
    async fn close(&self) -> Result<()> { Ok(()) }
    fn string(&self) -> String { "test DNS".into() }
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

pub(crate) struct StoredObject {
    pub(crate) info: ObjectInfo,
    pub(crate) data: Vec<u8>,
}

pub(crate) struct StoredUpload {
    pub(crate) bytes: Vec<u8>,
    pub(crate) etag: String,
    pub(crate) options: ObjectOptions,
}

impl StoredUpload {
    async fn read(data: &PutObjReader, options: ObjectOptions) -> Result<StoredUpload> {
        let mut bytes = Vec::new();
        let reader = data.reader.as_ref().expect("the write has a body reader").clone();
        tokio::io::AsyncReadExt::read_to_end(&mut s3lite_services::internal::hash::ArcReaderIo(reader), &mut bytes).await?;
        Ok(StoredUpload { bytes, etag: data.md5_current_hex_string(), options })
    }
}

pub(crate) struct StoredCopy {
    pub(crate) bytes: Vec<u8>,
    pub(crate) checksum: Vec<u8>,
    pub(crate) metadata_only: bool,
    pub(crate) metadata: std::collections::HashMap<String, String>,
    pub(crate) options: ObjectOptions,
}

/// Configures an archive tier and captures cleanup jobs before an expiry worker would run them.
pub(crate) fn archive_cleanup_queue(
    state: &'static AppState,
    objects: Arc<ScriptedObjects>,
) -> tokio::sync::mpsc::Receiver<ExpiryOpMsg> {
    let tiers = new_tier_config_mgr(&state.repl, state.host_ports());
    tiers.tiers.write().insert("COLD".into(), admin_types::TierConfig {
        name: "COLD".into(),
        type_: admin_types::S3,
        version: admin_types::TIER_CONFIG_VER.into(),
        s3: Some(admin_types::TierS3 {
            endpoint: "https://archive.example".into(),
            bucket: "archive".into(),
            ..Default::default()
        }),
        ..Default::default()
    });
    state.tiers.tier_config_mgr.svc_set(Some(Arc::new(tiers)));
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    state.ilm.set_expiry_state(Arc::new(ExpiryState {
        mu: parking_lot::RwLock::new(()),
        workers: parking_lot::RwLock::new(Some(Arc::new(vec![sender]))),
        ctx: Ctx::background(),
        obj_api: objects,
        stats: ExpiryStats::default(),
        app: state,
    }));
    receiver
}

/// An object layer that answers from the script below and records every call it received, in order.
///
/// A method that is not scripted answers with an error naming itself, so a test that reaches it learns at once which
/// part of the script it has to fill in; nothing here ever blocks or waits.
pub(crate) struct ScriptedObjects {
    pub(crate) calls: Mutex<Vec<String>>,
    pub(crate) locker: Arc<ScriptLocker>,
    pub(crate) lock_objects_error: Mutex<Option<Error>>,
    /// The answer of `get_bucket_info`; `None` means the bucket is not there.
    pub(crate) bucket: Option<BucketInfo>,
    pub(crate) bucket_info_error: Mutex<Option<Error>>,
    pub(crate) made_buckets: Mutex<Vec<(String, MakeBucketOptions)>>,
    pub(crate) make_bucket_error: Mutex<Option<Error>>,
    pub(crate) deleted_buckets: Mutex<Vec<(String, DeleteBucketOptions)>>,
    pub(crate) bucket_not_empty: bool,
    /// The answer of `get_object_info`; `None` means the object is not there.
    pub(crate) object: Option<ObjectInfo>,
    pub(crate) object_info_error: Mutex<Option<Error>>,
    pub(crate) object_metadata_error: Mutex<Option<Error>>,
    pub(crate) object_info_versions: Mutex<Vec<String>>,
    pub(crate) object_read_error: Mutex<Option<Error>>,
    pub(crate) delete_replication: Mutex<Vec<s3lite_services::cmd::ReplicateDecision>>,
    /// A state change that happens while a GET or HEAD waits for the object layer.
    pub(crate) during_lookup: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// A read that fails after the metadata and its preconditions have been checked.
    pub(crate) open_after_info_error: Mutex<Option<Error>>,
    /// A single persisted object served by `get_object_n_info`.
    pub(crate) stored_object: Option<StoredObject>,
    pub(crate) skip_read_precondition: std::sync::atomic::AtomicBool,
    pub(crate) read_error_after: Option<usize>,
    pub(crate) read_closed: Arc<tokio::sync::Notify>,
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
    pub(crate) multipart_info_error: Mutex<Option<Error>>,
    /// The answer of `new_multipart_upload`.
    pub(crate) new_upload: NewMultipartUploadResult,
    pub(crate) new_upload_options: Mutex<Vec<ObjectOptions>>,
    pub(crate) abort_error: Mutex<Option<Error>>,
    pub(crate) complete_error: Mutex<Option<Error>>,
    pub(crate) complete_gate: Option<Arc<tokio::sync::Notify>>,
    /// The answer of `put_object_part` and `copy_object_part`.
    pub(crate) part: PartInfo,
    /// The answer of every method that stores something (put, copy, delete, complete, tags, metadata).
    pub(crate) written: ObjectInfo,
    pub(crate) put_writes: Mutex<Vec<StoredUpload>>,
    pub(crate) part_writes: Mutex<Vec<StoredUpload>>,
    pub(crate) copied_parts: Mutex<Vec<(i64, i64, StoredUpload)>>,
    pub(crate) copy_plan: Mutex<Option<Result<CopyObjectPlan>>>,
    pub(crate) copy_writes: Mutex<Vec<StoredCopy>>,
    pub(crate) updated_object_metadata: Mutex<Vec<ObjectInfo>>,
    /// The answer of `get_object_tags`.
    pub(crate) object_tags: Option<tags::Tags>,
    pub(crate) tag_read_error: Mutex<Option<Error>>,
    pub(crate) tag_write_error: Mutex<Option<Error>>,
    pub(crate) tag_options: Mutex<Vec<ObjectOptions>>,
    pub(crate) restore_registration: Mutex<Option<Result<RestoreRequestStatus>>>,
    pub(crate) restore_failure: Mutex<Option<Error>>,
    pub(crate) restore_options: Mutex<Vec<ObjectOptions>>,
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
    pub(crate) delete_error: Mutex<Option<Error>>,
    pub(crate) delete_errors: Mutex<Vec<Option<Error>>>,
    pub(crate) single_deletes: Mutex<Vec<ObjectOptions>>,
    pub(crate) bulk_deletes: Mutex<Vec<Vec<ObjectToDelete>>>,
    pub(crate) bulk_delete_options: Mutex<Vec<ObjectOptions>>,
}

impl Default for ScriptedObjects {
    fn default() -> Self {
        ScriptedObjects {
            calls: Mutex::new(Vec::new()),
            locker: Arc::new(ScriptLocker::default()),
            lock_objects_error: Mutex::new(None),
            bucket: None,
            bucket_info_error: Mutex::new(None),
            made_buckets: Mutex::new(Vec::new()),
            make_bucket_error: Mutex::new(None),
            deleted_buckets: Mutex::new(Vec::new()),
            bucket_not_empty: false,
            object: None,
            object_info_error: Mutex::new(None),
            object_metadata_error: Mutex::new(None),
            object_info_versions: Mutex::new(Vec::new()),
            object_read_error: Mutex::new(None),
            delete_replication: Mutex::new(Vec::new()),
            during_lookup: Mutex::new(None),
            open_after_info_error: Mutex::new(None),
            stored_object: None,
            skip_read_precondition: false.into(),
            read_error_after: None,
            read_closed: Arc::new(tokio::sync::Notify::new()),
            buckets: Vec::new(),
            listing: ListObjectsInfo::default(),
            listing_fail: None,
            listing_v2: ListObjectsV2Info::default(),
            versions: ListObjectVersionsInfo::default(),
            uploads: ListMultipartsInfo::default(),
            parts: ListPartsInfo::default(),
            upload: MultipartInfo::default(),
            multipart_info_error: Mutex::new(None),
            new_upload: NewMultipartUploadResult::default(),
            new_upload_options: Mutex::new(Vec::new()),
            abort_error: Mutex::new(None),
            complete_error: Mutex::new(None),
            complete_gate: None,
            part: PartInfo::default(),
            written: ObjectInfo::default(),
            put_writes: Mutex::new(Vec::new()),
            part_writes: Mutex::new(Vec::new()),
            copied_parts: Mutex::new(Vec::new()),
            copy_plan: Mutex::new(None),
            copy_writes: Mutex::new(Vec::new()),
            updated_object_metadata: Mutex::new(Vec::new()),
            object_tags: None,
            tag_read_error: Mutex::new(None),
            tag_write_error: Mutex::new(None),
            tag_options: Mutex::new(Vec::new()),
            restore_registration: Mutex::new(None),
            restore_failure: Mutex::new(None),
            restore_options: Mutex::new(Vec::new()),
            health: HealthResult::default(),
            storage: StorageInfo::default(),
            backend: admin_types::BackendInfo::default(),
            drive_counts: Vec::new(),
            deleted: Vec::new(),
            delete_error: Mutex::new(None),
            delete_errors: Mutex::new(Vec::new()),
            single_deletes: Mutex::new(Vec::new()),
            bulk_deletes: Mutex::new(Vec::new()),
            bulk_delete_options: Mutex::new(Vec::new()),
        }
    }
}

impl ScriptedObjects {
    async fn check_write_condition(&self, object: ObjectRef<'_>, options: &ObjectOptions) -> Result<()> {
        if let Some(check) = &options.check_precond_fn {
            match self.object.as_ref().filter(|info| !info.delete_marker) {
                Some(current) if check(current.clone()).await => return Err(PreConditionFailed {}.into()),
                None if options.has_if_match => {
                    return Err(ObjectNotFound {
                        bucket: object.bucket.into(),
                        object: object.object.into(),
                        ..Default::default()
                    }.into());
                }
                _ => {}
            }
        }
        Ok(())
    }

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

struct FailedBody;

impl tokio::io::AsyncRead for FailedBody {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
        _: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Err(std::io::Error::other("object read failed")))
    }
}

/// The bucket policy system of the double. The caller a test builds carries no credential, so every access check a
/// handler makes inside its body is answered by the bucket policy of the process state: this answers it with one
/// verdict and records the action it was asked about, so an authorized handler can be driven without the IAM system.
pub(crate) struct ScriptPolicy {
    /// The checks this system was asked about, shared so a test can read it after the handler took the double.
    pub(crate) calls: Arc<Mutex<Vec<String>>>,
    /// The verdict every access check gets.
    pub(crate) allow: bool,
    /// When set, the verdict is per action: only these actions get `allow`, every other check gets the opposite.
    pub(crate) only: Option<Vec<policy::Action>>,
    /// The document `get_value` answers; when unset the policy system holds no policy for the bucket.
    pub(crate) document: Option<policy::BucketPolicy>,
}

impl Default for ScriptPolicy {
    fn default() -> Self {
        ScriptPolicy { calls: Arc::new(Mutex::new(Vec::new())), allow: true, only: None, document: None }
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
        self.document.clone().map(Arc::new).ok_or_else(|| anyhow!("not scripted: bucket policy"))
    }
    async fn is_allowed(&self, args: policy::BucketPolicyArgs) -> bool {
        self.calls.lock().push(format!("is_allowed {} {}", args.action, args.bucket_name));
        match self.only.as_ref() {
            Some(actions) => actions.contains(&args.action),
            None => self.allow,
        }
    }
}

/// The bucket metadata system of the double: the stored configuration of a bucket, answered from a script and recorded
/// when a handler changes it. Every bucket configuration operation of this crate reads or writes it.
#[derive(Default)]
pub(crate) struct ScriptMetadata {
    pub(crate) delete_errors: Mutex<std::collections::HashMap<String, Error>>,
    /// Lets overlapping requests reach the replication configuration read before either returns.
    pub(crate) replication_read_gate: Option<Arc<tokio::sync::Barrier>>,
    pub(crate) after_replication_delete: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    pub(crate) calls: Mutex<Vec<String>>,
    /// When set, every read and every change of a configuration fails with this message.
    pub(crate) fail: Option<String>,
    /// When set, only a change of a configuration fails with this message; the reads still answer.
    pub(crate) write_fail: Option<String>,
    /// `get_object_lock_config` answers that the bucket has no object lock configuration at all (a bucket that was not
    /// created with object lock), instead of the scripted configuration.
    pub(crate) no_object_lock: bool,
    /// The instant a change of a configuration reports.
    pub(crate) updated_at: Timestamp,
    pub(crate) policy: Option<policy::BucketPolicy>,
    pub(crate) tags: Option<tags::Tags>,
    pub(crate) sse: Option<encryption::BucketSSEConfig>,
    pub(crate) sse_read_error: Option<String>,
    pub(crate) cors_xml: Option<Vec<u8>>,
    pub(crate) cors: Option<cors::Config>,
    pub(crate) lifecycle: Option<lifecycle::Lifecycle>,
    pub(crate) lifecycle_on_disk: Option<Vec<u8>>,
    pub(crate) notification: Option<event::Config>,
    pub(crate) object_lock: Option<objectlock::Config>,
    /// The default object lock retention of the bucket, which the versioning guard reads before suspending.
    pub(crate) object_lock_retention: Option<objectlock::Retention>,
    pub(crate) versioning: Option<versioning::Versioning>,
    pub(crate) quota: Option<admin_types::BucketQuota>,
    pub(crate) replication: Option<replication::Config>,
    pub(crate) replication_missing: bool,
    pub(crate) replication_error: Option<String>,
    pub(crate) targets: Option<admin_types::BucketTargets>,
    pub(crate) cached_bucket: Option<BucketMetadata>,
    /// The changes a handler made here: (bucket, configuration file, the bytes it stored).
    pub(crate) written: Mutex<Vec<(String, String, Vec<u8>)>>,
    /// The complete bucket records accepted by the metadata store.
    pub(crate) saved: Mutex<Vec<BucketMetadata>>,
}

impl ScriptMetadata {
    /// The scripted configuration of one kind, with the instant it was stored.
    fn read<T: Clone>(&self, what: &str, scripted: &Option<T>) -> Result<(T, Timestamp)> {
        self.calls.lock().push(what.to_string());
        if let Some(why) = self.fail.clone() {
            return Err(anyhow!(why));
        }
        scripted.clone().map(|value| (value, self.updated_at)).ok_or_else(|| anyhow!("not scripted: {what}"))
    }
    /// The refusal a change of a configuration reports: `fail` breaks reads and writes alike, `write_fail` only a write.
    fn refusal(&self) -> Option<Error> {
        self.fail.clone().or_else(|| self.write_fail.clone()).map(|why| anyhow!(why))
    }
}

impl HubAny for ScriptMetadata {
    fn hub_as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn hub_into_any_arc(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> {
        self
    }
}

#[async_trait]
impl BucketConfigDocuments for ScriptMetadata {
    async fn get_bucket_policy(&self, bucket: &str) -> Result<(Arc<policy::BucketPolicy>, Timestamp)> {
        self.read("get_bucket_policy", &self.policy).map(|(value, at)| (Arc::new(value), at))
    }
    async fn get_tagging_config(&self, bucket: &str) -> Result<(Arc<tags::Tags>, Timestamp)> {
        self.read("get_tagging_config", &self.tags).map(|(value, at)| (Arc::new(value), at))
    }
    async fn get_sse_config(&self, bucket: &str) -> Result<(Arc<encryption::BucketSSEConfig>, Timestamp)> {
        self.calls.lock().push("get_sse_config".to_string());
        if let Some(why) = self.sse_read_error.as_ref().or(self.fail.as_ref()) {
            return Err(anyhow!(why.clone()));
        }
        let config = self.sse.clone().ok_or_else(|| BucketSSEConfigNotFound { bucket: bucket.to_string(), ..Default::default() })?;
        Ok((Arc::new(config), self.updated_at))
    }
    async fn get_cors_config_xml(&self, bucket: &str) -> Result<(Vec<u8>, Timestamp)> {
        self.calls.lock().push("get_cors_config_xml".to_string());
        if let Some(why) = &self.fail {
            return Err(anyhow!(why.clone()));
        }
        self.cors_xml.clone().map(|xml| (xml, self.updated_at)).ok_or_else(|| ConfigError::NotFound.into())
    }
    fn get_resident_cors_config(&self, bucket: &str) -> Result<(Arc<cors::Config>, Timestamp)> {
        self.calls.lock().push("get_resident_cors_config".into());
        if let Some(why) = self.fail.as_ref() {
            return Err(anyhow!(why.clone()));
        }
        match self.cors.as_ref() {
            Some(config) => Ok((Arc::new(config.clone()), self.updated_at)),
            None if self.cached_bucket.is_some() => Err(ConfigError::NotFound.into()),
            None => Err(anyhow!("bucket metadata is not resident for {bucket}")),
        }
    }
}

#[async_trait]
impl BucketConfigRules for ScriptMetadata {
    async fn get_lifecycle_config(&self, bucket: &str) -> Result<(Arc<lifecycle::Lifecycle>, Timestamp)> {
        self.read("get_lifecycle_config", &self.lifecycle).map(|(value, at)| (Arc::new(value), at))
    }
    async fn get_notification_config(&self, bucket: &str) -> Result<Option<Arc<event::Config>>> {
        self.calls.lock().push("get_notification_config".to_string());
        if let Some(why) = self.fail.clone() {
            return Err(anyhow!(why));
        }
        Ok(self.notification.clone().map(Arc::new))
    }
    async fn get_object_lock_config(&self, bucket: &str) -> Result<(Arc<objectlock::Config>, Timestamp)> {
        self.calls.lock().push("get_object_lock_config".to_string());
        if self.no_object_lock {
            return Err(Error::from(BucketObjectLockConfigNotFound { bucket: bucket.to_string(), ..Default::default() }));
        }
        if let Some(why) = self.fail.clone() {
            return Err(anyhow!(why));
        }
        self.object_lock.clone().map(|value| (Arc::new(value), self.updated_at)).ok_or_else(|| anyhow!("not scripted: get_object_lock_config"))
    }
    async fn get_versioning_config(&self, bucket: &str) -> Result<(Option<Arc<versioning::Versioning>>, Timestamp)> {
        self.calls.lock().push("get_versioning_config".to_string());
        if let Some(why) = self.fail.clone() {
            return Err(anyhow!(why));
        }
        Ok((self.versioning.clone().map(Arc::new), self.updated_at))
    }
    async fn get_quota_config(&self, ctx: &Ctx, bucket: &str) -> Result<(Option<Arc<admin_types::BucketQuota>>, Timestamp)> {
        self.calls.lock().push("get_quota_config".to_string());
        if let Some(why) = self.fail.clone() {
            return Err(anyhow!(why));
        }
        Ok((self.quota.clone().map(Arc::new), self.updated_at))
    }
}

#[async_trait]
impl BucketReplicationSources for ScriptMetadata {
    async fn get_replication_config(&self, ctx: &Ctx, bucket: &str) -> Result<(Arc<replication::Config>, Timestamp)> {
        if let Some(gate) = &self.replication_read_gate {
            gate.wait().await;
        }
        if let Some(why) = &self.replication_error {
            self.calls.lock().push("get_replication_config".into());
            return Err(anyhow!(why.clone()));
        }
        if self.replication_missing && self.fail.is_none() {
            self.calls.lock().push("get_replication_config".into());
            return Err(BucketReplicationConfigNotFound { bucket: bucket.into(), ..Default::default() }.into());
        }
        self.read("get_replication_config", &self.replication).map(|(value, at)| (Arc::new(value), at))
    }
    async fn get_bucket_targets_config(&self, bucket: &str) -> Result<Arc<admin_types::BucketTargets>> {
        self.read("get_bucket_targets_config", &self.targets).map(|(value, _)| Arc::new(value))
    }
    async fn get_config_from_disk(&self, ctx: &Ctx, bucket: &str) -> Result<BucketMetadata> {
        self.calls.lock().push("get_config_from_disk".to_string());
        let xml = self.lifecycle_on_disk.clone().ok_or_else(|| anyhow!("not scripted: the bucket metadata on the drives"))?;
        Ok(BucketMetadata { name: bucket.to_string(), lifecycle_config_xml: xml, ..Default::default() })
    }
    async fn created_at(&self, bucket: &str) -> Result<Timestamp> {
        self.calls.lock().push("created_at".to_string());
        Ok(self.updated_at)
    }
}

#[async_trait]
impl BucketConfigUpdates for ScriptMetadata {
    async fn update(&self, ctx: &Ctx, bucket: &str, config_file: &str, config_data: Vec<u8>) -> Result<Timestamp> {
        self.calls.lock().push(format!("update {bucket} {config_file}"));
        if let Some(why) = self.refusal() {
            return Err(anyhow!(why));
        }
        self.written.lock().push((bucket.to_string(), config_file.to_string(), config_data));
        Ok(self.updated_at)
    }
    async fn delete(&self, ctx: &Ctx, bucket: &str, config_file: &str) -> Result<Timestamp> {
        self.calls.lock().push(format!("delete {bucket} {config_file}"));
        if let Some(error) = self.delete_errors.lock().remove(config_file) {
            return Err(error);
        }
        if let Some(why) = self.refusal() {
            return Err(anyhow!(why));
        }
        self.written.lock().push((bucket.to_string(), config_file.to_string(), Vec::new()));
        if config_file == s3lite_services::cmd::BUCKET_REPLICATION_CONFIG
            && let Some(change) = self.after_replication_delete.lock().take()
        {
            change();
        }
        Ok(self.updated_at)
    }
    async fn update_and_parse_metadata(&self, ctx: &Ctx, change: BucketConfigChange<'_>) -> (BucketMetadataUpdate, Option<Error>) {
        self.calls.lock().push(format!("update_and_parse_metadata {} {}", change.bucket, change.file));
        if let Some(why) = self.refusal() {
            return (BucketMetadataUpdate::default(), Some(anyhow!(why)));
        }
        self.written.lock().push((change.bucket.to_string(), change.file.to_string(), change.data.clone()));
        (BucketMetadataUpdate { meta: BucketMetadata::default(), updated_at: self.updated_at, changed: true }, None)
    }
    async fn update_expiry_lc_config(&self, ctx: &Ctx, bucket: &str, exp_lc_config: Option<&str>, updated_at: Timestamp) -> Result<()> {
        self.calls.lock().push(format!("update_expiry_lc_config {bucket} {}", exp_lc_config.unwrap_or_default()));
        self.refusal().map_or(Ok(()), |why| Err(anyhow!(why)))
    }
}

#[async_trait]
impl BucketMetadataStore for ScriptMetadata {
    async fn save_metadata(&self, ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>, metadata: &mut BucketMetadata) -> Result<()> {
        self.calls.lock().push("save_metadata".to_string());
        if let Some(error) = self.refusal() {
            return Err(error);
        }
        self.saved.lock().push(metadata.clone());
        Ok(())
    }
    fn set(&self, bucket: &str, metadata: BucketMetadata) {
        self.calls.lock().push("set".to_string());
    }
    fn get_value(&self, bucket: &str) -> (BucketMetadata, Result<()>) {
        self.calls.lock().push("get_value".to_string());
        match self.cached_bucket.as_ref().filter(|metadata| metadata.name == bucket) {
            Some(metadata) => (metadata.clone(), Ok(())),
            None => (BucketMetadata::default(), Err(anyhow!("not scripted: the bucket metadata of the cache"))),
        }
    }
}

#[async_trait]
impl BucketMetadataRegistry for ScriptMetadata {
    async fn initialize(self: Arc<Self>, ctx: &Ctx, buckets: Vec<String>, obj_api: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        Err(anyhow!("not scripted: initialize"))
    }
    fn initialized(&self) -> bool {
        false
    }
    fn remove_entries(&self, buckets: &[String]) {}
    fn count(&self) -> usize {
        0
    }
}

impl BucketMetadataRefresh for ScriptMetadata {
    fn reset(&self) {}
}

/// The same double answers the versioning system: the data path asks whether a bucket (or one of its prefixes) is
/// versioned, and the versioning operation reads the whole stored configuration.
#[async_trait]
impl BucketVersioningQueries for ScriptMetadata {
    async fn enabled(&self, bucket: &str) -> bool {
        self.calls.lock().push("enabled".to_string());
        self.versioning.clone().is_some_and(|value| value.enabled())
    }
    async fn prefix_enabled(&self, bucket: &str, prefix: &str) -> bool {
        self.calls.lock().push(format!("prefix_enabled {prefix}"));
        self.versioning.clone().is_some_and(|value| value.prefix_enabled(prefix))
    }
    async fn suspended(&self, bucket: &str) -> bool {
        self.calls.lock().push("suspended".to_string());
        self.versioning.clone().is_some_and(|value| value.suspended())
    }
    async fn prefix_suspended(&self, bucket: &str, prefix: &str) -> bool {
        self.calls.lock().push(format!("prefix_suspended {prefix}"));
        self.versioning.clone().is_some_and(|value| value.prefix_suspended(prefix))
    }
    async fn get_value(&self, bucket: &str) -> Result<versioning::Versioning> {
        self.read("get_versioning_value", &self.versioning).map(|(value, _)| value)
    }
}

/// The same double answers the object lock system: the default retention of the bucket, which the write paths and the
/// versioning guard read.
#[async_trait]
impl BucketObjectLockQueries for ScriptMetadata {
    async fn get_value(&self, bucket_name: &str) -> Result<objectlock::Retention> {
        self.read("get_object_lock_retention", &self.object_lock_retention).map(|(value, _)| value)
    }
}

/// The event notifier of the double: the target list a notification configuration is checked against, and the buckets
/// whose rules a handler handed over. No target is configured and nothing is delivered or started.
pub(crate) struct ScriptNotifier {
    pub(crate) calls: Mutex<Vec<String>>,
    /// The list `target_list` answers; a test adds targets to it when a queue must name a known target.
    pub(crate) targets: Arc<event::TargetList>,
    /// The buckets whose rules map a handler set, in order.
    pub(crate) rules: Mutex<Vec<String>>,
}

impl Default for ScriptNotifier {
    fn default() -> Self {
        ScriptNotifier { calls: Mutex::new(Vec::new()), targets: event::new_target_list(&Ctx::background()), rules: Mutex::new(Vec::new()) }
    }
}

impl HubAny for ScriptNotifier {
    fn hub_as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn hub_into_any_arc(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> {
        self
    }
}

impl NotificationTargets for ScriptNotifier {
    fn target_list(&self) -> Arc<event::TargetList> {
        self.calls.lock().push("target_list".to_string());
        self.targets.clone()
    }
    fn targets(&self) -> Vec<Arc<dyn event::Target>> {
        self.calls.lock().push("targets".to_string());
        Vec::new()
    }
    fn get_arn_list(&self) -> Vec<String> {
        self.calls.lock().push("get_arn_list".to_string());
        Vec::new()
    }
    fn init_bucket_targets(&self) -> Result<()> {
        self.calls.lock().push("init_bucket_targets".to_string());
        Ok(())
    }
}

impl NotificationRules for ScriptNotifier {
    fn set(&self, bucket: &str, metadata: &BucketMetadata) {
        self.calls.lock().push(format!("set {bucket}"));
    }
    fn add_rules_map(&self, bucket_name: &str, rules_map: event::RulesMap) {
        self.rules.lock().push(bucket_name.to_string());
    }
    fn remove_notification(&self, bucket_name: &str) {
        self.calls.lock().push(format!("remove_notification {bucket_name}"));
    }
    fn remove_all_bucket_targets(&self) {
        self.calls.lock().push("remove_all_bucket_targets".to_string());
    }
    fn deliver_entry(&self, args: EventArgs) {
        self.calls.lock().push(format!("deliver_entry {}", args.event_name));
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
    let (request, objects, _) = request_with_metadata(api, target, method, uri, headers, input, script, access, ScriptMetadata::default());
    (request, objects)
}

/// The same request with a chosen bucket metadata system as well: the bucket configuration operations read and change
/// the stored configuration of a bucket through it. The test keeps the `ScriptMetadata` it passes here.
pub(crate) fn request_with_metadata<T>(
    api: &str,
    target: (&str, &str),
    method: http::Method,
    uri: &str,
    headers: http::HeaderMap,
    input: T,
    script: ScriptedObjects,
    access: ScriptPolicy,
    meta: ScriptMetadata,
) -> (S3Request<T>, Arc<ScriptedObjects>, Arc<ScriptMetadata>) {
    let (request, objects, meta, _notifier) = request_with_notifier(api, target, method, uri, headers, input, script, access, meta, ScriptNotifier::default());
    (request, objects, meta)
}

/// The same request with a chosen event notifier as well: a notification configuration is checked against the targets
/// the notifier holds and its rules are handed to it. The test keeps the `ScriptNotifier` it passes here.
pub(crate) fn request_with_notifier<T>(
    api: &str,
    target: (&str, &str),
    method: http::Method,
    uri: &str,
    headers: http::HeaderMap,
    input: T,
    script: ScriptedObjects,
    access: ScriptPolicy,
    meta: ScriptMetadata,
    notifier: ScriptNotifier,
) -> (S3Request<T>, Arc<ScriptedObjects>, Arc<ScriptMetadata>, Arc<ScriptNotifier>) {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let objects = Arc::new(script);
    state.infra.objects.svc_set(Some(objects.clone() as Arc<dyn ObjectLayer>));
    let access = Arc::new(access);
    state.buckets.policy_sys.svc_set(Some(access as Arc<dyn PolicySysHandle>));
    let meta = Arc::new(meta);
    state.buckets.bucket_metadata_sys.svc_set(Some(meta.clone() as Arc<dyn BucketMetadataHandle>));
    state.ilm.set_lifecycle_sys(new_lifecycle_sys_over(&state.buckets.bucket_metadata_sys, &state.tele, state.host_ports()).into());
    let notifier = Arc::new(notifier);
    state.buckets.bucket_versioning_sys.svc_set(Some(meta.clone() as Arc<dyn BucketVersioningHandle>));
    state.buckets.bucket_object_lock_sys.svc_set(Some(meta.clone() as Arc<dyn BucketObjectLockHandle>));
    state.notify.event_notifier.svc_set(Some(notifier.clone() as Arc<dyn EventNotifierHandle>));
    let uri: http::Uri = uri.parse().expect("a test uri");
    let head = Arc::new(crate::ctx::head_of(&method, &uri, &headers, &ConnMeta::detached()));
    let ctx = crate::ctx::new_ctx(state.host_ports(), state.host_ports(), api, target, &head, Some("req-9".to_string()));
    let mut extensions = http::Extensions::new();
    extensions.insert(crate::ctx::Prepared { ctx, head, state, host: state.host_ports() });
    (S3Request { input, method, uri, headers, extensions, credentials: None, region: None, service: None, trailing_headers: None }, objects, meta, notifier)
}

/// The headers of a request as the server hands them to the handler.
pub(crate) fn headers(pairs: &[(&str, &str)]) -> http::HeaderMap {
    let mut map = http::HeaderMap::new();
    for (name, value) in pairs {
        map.insert(http::HeaderName::from_bytes(name.as_bytes()).expect("a valid header name"), http::HeaderValue::from_str(value).expect("a valid header value"));
    }
    map
}

pub(crate) fn signed_peer_request(
    state: &'static AppState,
    request: s3lite_services::s3_client::signer::SignRequest,
    body: bytes::Bytes,
) -> http::Request<axum::body::Body> {
    use s3lite_services::cmd::{AuthCtx, new_iam_handle};
    use s3lite_services::internal::auth;

    let credentials = auth::create_credentials("test-peer", "test-peer-secret").unwrap();
    *state.iam.active_cred.write() = credentials.clone();
    state.iam.iam_sys.svc_set(Some(new_iam_handle(AuthCtx::of(state))));
    signed_request(request, body, &credentials)
}

pub(crate) fn signed_request(
    mut request: s3lite_services::s3_client::signer::SignRequest,
    body: bytes::Bytes,
    credentials: &s3lite_services::internal::auth::Credentials,
) -> http::Request<axum::body::Body> {
    use s3lite_services::s3_client::signer::{SignParams, sign_v4};

    let signer = SignParams::new(&credentials.access_key, &credentials.secret_key, "", "us-east-1");
    let payload_hash = request.header("x-amz-content-sha256").unwrap_or("UNSIGNED-PAYLOAD").to_owned();
    request.set_header("x-amz-content-sha256", &payload_hash);
    request.set_header("content-length", &body.len().to_string());
    sign_v4(&mut request, &signer, &payload_hash, Timestamp::now());

    let mut query = s3lite_urlkit::Values::new();
    for (key, value) in request.query {
        query.entry(key).or_default().push(value);
    }
    let uri = if query.is_empty() {
        request.path
    } else {
        format!("{}?{}", request.path, query.encode_value())
    };
    let mut builder = http::Request::builder().method(request.method.as_str()).uri(uri).header("host", request.host);
    for (name, value) in request.headers {
        builder = builder.header(name, value);
    }
    builder.body(axum::body::Body::from(body)).unwrap()
}
