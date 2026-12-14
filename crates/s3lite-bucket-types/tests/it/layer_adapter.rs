use anyhow::{Error, Result};
use async_trait::async_trait;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions,
};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::BucketPrefix;
use s3lite_ports::ports::object::CopyPartSpec;
use s3lite_ports::ports::object::CopySpec;
use s3lite_ports::ports::object::ListObjectsArgs;
use s3lite_ports::ports::object::ListObjectsV2Args;
use s3lite_ports::ports::object::ListUploadsArgs;
use s3lite_ports::ports::object::ListVersionsArgs;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_ports::ports::object::PartRef;
use s3lite_ports::ports::object::PartsPage;
use s3lite_ports::ports::object::ReadRequest;
use s3lite_ports::ports::object::UploadRef;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_s3client::pkg::tags;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo, ListObjectVersionsInfo, ListObjectsInfo,
    ListObjectsV2Info, ListPartsInfo, MultipartInfo, NewMultipartUploadResult, ObjectInfo, PartInfo, StorageInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use std::sync::Arc;

use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::sync::Mutex;

struct MetadataStore {
    dirs: SysDirs,
    bytes: Mutex<Option<Vec<u8>>>,
    calls: Mutex<Vec<&'static str>>,
}

#[async_trait]
impl ObjectLayer for MetadataStore {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &SysDirs {
        &self.dirs
    }

    async fn list_buckets(&self, _: &Ctx, _: BucketOptions) -> Result<Vec<BucketInfo>> {
        panic!("unexpected list");
    }
    async fn heal_bucket(&self, _: &Ctx, _: &str, _: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        panic!("unexpected heal");
    }
    async fn heal_format(&self, _: &Ctx, _: bool) -> Result<admin_types::HealResultItem> {
        panic!("unexpected heal");
    }
    async fn heal_object(
        &self,
        _: &Ctx,
        _: ObjectRef<'_>,
        _: &str,
        _: admin_types::HealOpts,
    ) -> (admin_types::HealResultItem, Option<Error>) {
        panic!("unexpected heal");
    }
    async fn heal_objects(
        &self,
        _: &Ctx,
        _: BucketPrefix<'_>,
        _: admin_types::HealOpts,
        _: HealObjectFn,
    ) -> Result<()> {
        panic!("unexpected heal");
    }
    fn new_ns_lock(&self, _: &str, _: &[&str]) -> Arc<dyn RWLocker> {
        panic!("unexpected lock");
    }

    fn new_object_ns_lock(&self, _bucket: &str, _object: &str) -> Arc<dyn RWLocker> {
        panic!("unexpected metadata object layer call: new_object_ns_lock");
    }

    async fn lock_objects(
        &self,
        _ctx: &Ctx,
        _reqs: &[ObjectLockRequest],
    ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        panic!("unexpected metadata object layer call: lock_objects");
    }

    async fn prepare_copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        panic!("unexpected metadata object layer call: prepare_copy_object");
    }

    async fn shutdown(&self, _ctx: &Ctx) -> Result<()> {
        panic!("unexpected metadata object layer call: shutdown");
    }

    async fn ns_scanner(
        &self,
        _ctx: &Ctx,
        _updates: tokio::sync::mpsc::Sender<DataUsageInfo>,
        _want_cycle: u32,
        _scan_mode: admin_types::HealScanMode,
    ) -> Result<()> {
        panic!("unexpected metadata object layer call: ns_scanner");
    }

    fn backend_info(&self) -> admin_types::BackendInfo {
        panic!("unexpected metadata object layer call: backend_info");
    }

    fn legacy(&self) -> bool {
        panic!("unexpected metadata object layer call: legacy");
    }

    async fn storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        panic!("unexpected metadata object layer call: storage_info");
    }

    async fn local_storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        panic!("unexpected metadata object layer call: local_storage_info");
    }

    async fn make_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: MakeBucketOptions) -> Result<()> {
        panic!("unexpected metadata object layer call: make_bucket");
    }

    async fn get_bucket_info(&self, _: &Ctx, bucket: &str, options: BucketOptions) -> Result<BucketInfo> {
        assert!(options.no_metadata);
        self.calls.lock().unwrap().push("bucket");
        Ok(BucketInfo {
            name: bucket.into(),
            created: Timestamp::from_secs_nanos(1_700_000_000, 0),
            ..Default::default()
        })
    }

    async fn delete_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: DeleteBucketOptions) -> Result<()> {
        panic!("unexpected metadata object layer call: delete_bucket");
    }

    async fn list_objects(&self, _ctx: &Ctx, _args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        panic!("unexpected metadata object layer call: list_objects");
    }

    async fn list_objects_v2(&self, _ctx: &Ctx, _args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        panic!("unexpected metadata object layer call: list_objects_v2");
    }

    async fn list_object_versions(&self, _ctx: &Ctx, _args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        panic!("unexpected metadata object layer call: list_object_versions");
    }

    async fn walk(
        &self,
        _ctx: &Ctx,
        _scope: BucketPrefix<'_>,
        _results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        _options: WalkOptions,
    ) -> Result<()> {
        panic!("unexpected metadata object layer call: walk");
    }

    async fn get_object_n_info(
        &self,
        _: &Ctx,
        key: ObjectRef<'_>,
        _: ReadRequest,
        _: ObjectOptions,
    ) -> Result<GetObjectReader> {
        assert_eq!(key.bucket, self.dirs.meta());
        assert_eq!(key.object, "buckets/photos/.metadata.bin");
        self.calls.lock().unwrap().push("read");
        let bytes = self
            .bytes
            .lock()
            .unwrap()
            .clone()
            .ok_or(StorageError::DiskAccessDenied)?;
        Ok(GetObjectReader {
            reader: Box::new(std::io::Cursor::new(bytes)),
            obj_info: ObjectInfo::default(),
            clean_up_fns: Vec::new(),
            once: std::sync::Once::new(),
        })
    }

    async fn get_object_info(&self, _: &Ctx, bucket: &str, key: &str, _: ObjectOptions) -> Result<ObjectInfo> {
        assert_eq!(bucket, self.dirs.meta());
        assert_eq!(key, "buckets/photos/.metadata.bin");
        self.calls.lock().unwrap().push("probe");
        Ok(ObjectInfo::default())
    }

    async fn put_object(
        &self,
        _: &Ctx,
        key: ObjectRef<'_>,
        data: PutObjReader,
        options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        assert_eq!(key.bucket, self.dirs.meta());
        assert_eq!(key.object, "buckets/photos/.metadata.bin");
        assert!(options.max_parity);
        self.calls.lock().unwrap().push("write");
        let mut bytes = Vec::new();
        let mut source = data.reader.as_ref().expect("configuration hash reader").as_ref();
        std::io::Read::read_to_end(&mut source, &mut bytes)?;
        *self.bytes.lock().unwrap() = Some(bytes);
        Ok(ObjectInfo::default())
    }

    async fn copy_object(&self, _: &Ctx, _: CopySpec<'_>) -> Result<ObjectInfo> {
        panic!("unexpected copy");
    }

    async fn delete_object(&self, _: &Ctx, bucket: &str, key: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        assert_eq!(bucket, self.dirs.meta());
        assert_eq!(key, "buckets/photos/.metadata.bin");
        assert!(options.delete_prefix && options.delete_prefix_object);
        self.calls.lock().unwrap().push("delete");
        self.bytes.lock().unwrap().take();
        Ok(ObjectInfo::default())
    }

    async fn delete_objects(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _objects: Vec<ObjectToDelete>,
        _options: ObjectOptions,
    ) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        panic!("unexpected metadata object layer call: delete_objects");
    }

    async fn transition_object(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions) -> Result<()> {
        panic!("unexpected metadata object layer call: transition_object");
    }

    async fn restore_transitioned_object(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected metadata object layer call: restore_transitioned_object");
    }

    async fn restore_request(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _options: ObjectOptions,
        _target: ObjectInfo,
    ) -> Result<RestoreRequestStatus> {
        panic!("unexpected metadata object layer call: restore_request");
    }

    async fn list_multipart_uploads(&self, _ctx: &Ctx, _args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        panic!("unexpected metadata object layer call: list_multipart_uploads");
    }

    async fn new_multipart_upload(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<NewMultipartUploadResult> {
        panic!("unexpected metadata object layer call: new_multipart_upload");
    }

    async fn copy_object_part(&self, _ctx: &Ctx, _spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        panic!("unexpected metadata object layer call: copy_object_part");
    }

    async fn put_object_part(
        &self,
        _ctx: &Ctx,
        _part: PartRef<'_>,
        _data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<PartInfo> {
        panic!("unexpected metadata object layer call: put_object_part");
    }

    async fn get_multipart_info(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _options: ObjectOptions,
    ) -> Result<MultipartInfo> {
        panic!("unexpected metadata object layer call: get_multipart_info");
    }

    async fn list_object_parts(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _page: PartsPage,
        _options: ObjectOptions,
    ) -> Result<ListPartsInfo> {
        panic!("unexpected metadata object layer call: list_object_parts");
    }

    async fn abort_multipart_upload(&self, _ctx: &Ctx, _upload: UploadRef<'_>, _options: ObjectOptions) -> Result<()> {
        panic!("unexpected metadata object layer call: abort_multipart_upload");
    }

    async fn complete_multipart_upload(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _uploaded_parts: Vec<CompletePart>,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected metadata object layer call: complete_multipart_upload");
    }

    fn get_disks(&self, _pool_idx: i32, _set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        panic!("unexpected metadata object layer call: get_disks");
    }

    fn set_drive_counts(&self) -> Vec<i32> {
        panic!("unexpected metadata object layer call: set_drive_counts");
    }

    async fn check_abandoned_parts(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: admin_types::HealOpts,
    ) -> Result<()> {
        panic!("unexpected metadata object layer call: check_abandoned_parts");
    }

    async fn health(&self, _ctx: &Ctx, _options: HealthOptions) -> HealthResult {
        panic!("unexpected metadata object layer call: health");
    }

    async fn put_object_metadata(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected metadata object layer call: put_object_metadata");
    }

    async fn decom_tiered_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _file_info: FileInfo,
        _options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected metadata object layer call: decom_tiered_object");
    }

    async fn put_object_tags(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _tags: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected metadata object layer call: put_object_tags");
    }

    async fn get_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<Option<tags::Tags>> {
        panic!("unexpected metadata object layer call: get_object_tags");
    }

    async fn delete_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected metadata object layer call: delete_object_tags");
    }
}

#[tokio::test]
async fn bucket_documents_pass_through_the_object_layer_with_the_system_directory() {
    let backend = Arc::new(MetadataStore {
        dirs: SysDirs::standard(),
        bytes: Mutex::default(),
        calls: Mutex::default(),
    });
    let layer: Arc<dyn ObjectLayer> = backend.clone();
    let ctx = Ctx::background();
    let bed = s3lite_host_ports::HostBed::new();
    let mut metadata = s3lite_bucket_types::new_bucket_metadata("photos");
    let key = "buckets/photos/.metadata.bin";
    s3lite_bucket_types::ensure_bucket_metadata_created(&ctx, layer.as_ref(), &mut metadata)
        .await
        .unwrap();
    assert_eq!(metadata.created, Timestamp::from_secs_nanos(1_700_000_000, 0));
    s3lite_bucket_types::ensure_bucket_metadata_created(&ctx, layer.as_ref(), &mut metadata)
        .await
        .unwrap();
    let (_, invalid) = s3lite_bucket_types::read_bucket_metadata(&ctx, &layer, "").await;
    assert!(invalid.is_some());
    metadata.save(bed.ports(), &ctx, &layer).await.unwrap();
    s3lite_bucket_types::check_config(&ctx, &layer, key).await.unwrap();
    let (decoded, error) = s3lite_bucket_types::read_bucket_metadata(&ctx, &layer, "photos").await;
    assert!(error.is_none());
    assert_eq!(decoded.name, "photos");
    assert_eq!(decoded.created, metadata.created);
    s3lite_bucket_types::delete_config(&ctx, &layer, key).await.unwrap();
    let (_, error) = s3lite_bucket_types::read_bucket_metadata(&ctx, &layer, "photos").await;
    assert!(s3lite_errkit::has(&error.unwrap(), &StorageError::DiskAccessDenied));
    assert_eq!(
        *backend.calls.lock().unwrap(),
        ["bucket", "write", "probe", "read", "delete", "read"]
    );
}

#[tokio::test]
async fn a_stored_document_with_a_bad_header_is_refused() {
    let backend = Arc::new(MetadataStore {
        dirs: SysDirs::standard(),
        bytes: Mutex::default(),
        calls: Mutex::default(),
    });
    let layer: Arc<dyn ObjectLayer> = backend.clone();
    let cases: [(&[u8], &str); 3] = [
        (&[1, 0, 1, 0], "loadBucketMetadata: no data"),
        (&[2, 0, 1, 0, 0x80], "loadBucketMetadata: unknown format: 2"),
        (&[1, 0, 2, 0, 0x80], "loadBucketMetadata: unknown version: 2"),
    ];
    for (bytes, expected) in cases {
        *backend.bytes.lock().unwrap() = Some(bytes.to_vec());
        let (_, error) = s3lite_bucket_types::read_bucket_metadata(&Ctx::background(), &layer, "photos").await;
        assert_eq!(error.expect("refused").to_string(), expected);
    }
}
