use anyhow::{Error, Result};
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::engine_vocab::RestoreRequestStatus;
use s3lite_ports::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, MakeBucketOptions, ObjectOptions, WalkOptions,
};
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs,
    ListVersionsArgs, ObjectLayer, ObjectRef, PartRef, PartsPage, ReadRequest, UploadRef,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{
    BucketInfo, CompletePart, DataUsageInfo, FileInfo, ListMultipartsInfo,
    ListObjectVersionsInfo, ListObjectsInfo, ListObjectsV2Info, ListPartsInfo, MultipartInfo,
    NewMultipartUploadResult, ObjectInfo, ObjectNotFound, PartInfo, StorageInfo,
};
use s3lite_types::reloc::erasure::{CopyObjectPlan, HealObjectFn, HealthOptions, HealthResult, ObjectLockRequest};
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete};
use std::sync::Arc;

use crate::admin_types;
use crate::s3_client::pkg::tags;
use crate::{
    AppState, MetricsGroupOpts, collect_local_disks_metrics, get_cluster_health_metrics,
    get_cluster_storage_metrics, get_local_storage_metrics, new_cluster_storage_info_cache,
    new_data_usage_info_cache, new_e_set_health_result_cache, storage_metrics_prometheus,
};
use std::collections::HashSet;

mod bucket_usage;
mod replication;
mod site;
mod tiers;

struct MetricsObjectLayer {
    storage: StorageInfo,
    health: HealthResult,
    usage: Option<&'static [u8]>,
    sys_dirs: SysDirs,
}

#[async_trait]
impl ObjectLayer for MetricsObjectLayer {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn sys_dirs(&self) -> &s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        &self.sys_dirs
    }

    fn new_ns_lock(&self, _bucket: &str, _objects: &[&str]) -> Arc<dyn RWLocker> {
        panic!("unexpected object-layer operation: new_ns_lock")
    }

    fn new_object_ns_lock(&self, _bucket: &str, _object: &str) -> Arc<dyn RWLocker> {
        panic!("unexpected object-layer operation: new_object_ns_lock")
    }

    async fn lock_objects(
        &self,
        _ctx: &Ctx,
        _reqs: &[ObjectLockRequest],
    ) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        panic!("unexpected object-layer operation: lock_objects")
    }

    async fn prepare_copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<CopyObjectPlan> {
        panic!("unexpected object-layer operation: prepare_copy_object")
    }

    async fn shutdown(&self, _ctx: &Ctx) -> Result<()> {
        panic!("unexpected object-layer operation: shutdown")
    }

    async fn ns_scanner(
        &self,
        _ctx: &Ctx,
        _updates: tokio::sync::mpsc::Sender<DataUsageInfo>,
        _want_cycle: u32,
        _scan_mode: admin_types::HealScanMode,
    ) -> Result<()> {
        panic!("unexpected object-layer operation: ns_scanner")
    }

    fn backend_info(&self) -> admin_types::BackendInfo {
        self.storage.backend.clone()
    }

    fn legacy(&self) -> bool {
        false
    }

    async fn storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        self.storage.clone()
    }

    async fn local_storage_info(&self, _ctx: &Ctx, _metrics: bool) -> StorageInfo {
        self.storage.clone()
    }

    async fn make_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: MakeBucketOptions) -> Result<()> {
        panic!("unexpected object-layer operation: make_bucket")
    }

    async fn get_bucket_info(&self, _ctx: &Ctx, _bucket: &str, _options: BucketOptions) -> Result<BucketInfo> {
        panic!("unexpected object-layer operation: get_bucket_info")
    }

    async fn list_buckets(&self, _ctx: &Ctx, _options: BucketOptions) -> Result<Vec<BucketInfo>> {
        panic!("unexpected object-layer operation: list_buckets")
    }

    async fn delete_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: DeleteBucketOptions) -> Result<()> {
        panic!("unexpected object-layer operation: delete_bucket")
    }

    async fn list_objects(&self, _ctx: &Ctx, _args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        panic!("unexpected object-layer operation: list_objects")
    }

    async fn list_objects_v2(&self, _ctx: &Ctx, _args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        panic!("unexpected object-layer operation: list_objects_v2")
    }

    async fn list_object_versions(&self, _ctx: &Ctx, _args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        panic!("unexpected object-layer operation: list_object_versions")
    }

    async fn walk(
        &self,
        _ctx: &Ctx,
        _scope: BucketPrefix<'_>,
        _results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>,
        _options: WalkOptions,
    ) -> Result<()> {
        panic!("unexpected object-layer operation: walk")
    }

    async fn get_object_n_info(
        &self,
        _ctx: &Ctx,
        object: ObjectRef<'_>,
        _request: ReadRequest,
        _options: ObjectOptions,
    ) -> Result<GetObjectReader> {
        assert_eq!(object.bucket, self.sys_dirs.meta());
        match self.usage {
            Some(bytes) if object.object == crate::DATA_USAGE_OBJ_NAME_PATH => Ok(GetObjectReader {
                reader: Box::new(std::io::Cursor::new(bytes)),
                obj_info: ObjectInfo::default(),
                clean_up_fns: Vec::new(),
                once: std::sync::Once::new(),
            }),
            _ => Err(ObjectNotFound::default().into()),
        }
    }

    async fn get_object_info(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions)
        -> Result<ObjectInfo> {
        panic!("unexpected object-layer operation: get_object_info")
    }

    async fn put_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object-layer operation: put_object")
    }

    async fn copy_object(&self, _ctx: &Ctx, _spec: CopySpec<'_>) -> Result<ObjectInfo> {
        panic!("unexpected object-layer operation: copy_object")
    }

    async fn delete_object(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions) -> Result<ObjectInfo> {
        panic!("unexpected object-layer operation: delete_object")
    }

    async fn delete_objects(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _objects: Vec<ObjectToDelete>,
        _options: ObjectOptions,
    ) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        panic!("unexpected object-layer operation: delete_objects")
    }

    async fn transition_object(&self, _ctx: &Ctx, _bucket: &str, _object: &str, _options: ObjectOptions) -> Result<()> {
        panic!("unexpected object-layer operation: transition_object")
    }

    async fn restore_transitioned_object(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected object-layer operation: restore_transitioned_object")
    }

    async fn restore_request(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _options: ObjectOptions,
        _target: ObjectInfo,
    ) -> Result<RestoreRequestStatus> {
        panic!("unexpected object-layer operation: restore_request")
    }

    async fn list_multipart_uploads(&self, _ctx: &Ctx, _args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo> {
        panic!("unexpected object-layer operation: list_multipart_uploads")
    }

    async fn new_multipart_upload(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<NewMultipartUploadResult> {
        panic!("unexpected object-layer operation: new_multipart_upload")
    }

    async fn copy_object_part(&self, _ctx: &Ctx, _spec: CopyPartSpec<'_>) -> Result<PartInfo> {
        panic!("unexpected object-layer operation: copy_object_part")
    }

    async fn put_object_part(
        &self,
        _ctx: &Ctx,
        _part: PartRef<'_>,
        _data: PutObjReader,
        _options: ObjectOptions,
    ) -> Result<PartInfo> {
        panic!("unexpected object-layer operation: put_object_part")
    }

    async fn get_multipart_info(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _options: ObjectOptions,
    ) -> Result<MultipartInfo> {
        panic!("unexpected object-layer operation: get_multipart_info")
    }

    async fn list_object_parts(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _page: PartsPage,
        _options: ObjectOptions,
    ) -> Result<ListPartsInfo> {
        panic!("unexpected object-layer operation: list_object_parts")
    }

    async fn abort_multipart_upload(&self, _ctx: &Ctx, _upload: UploadRef<'_>, _options: ObjectOptions) -> Result<()> {
        panic!("unexpected object-layer operation: abort_multipart_upload")
    }

    async fn complete_multipart_upload(
        &self,
        _ctx: &Ctx,
        _upload: UploadRef<'_>,
        _uploaded_parts: Vec<CompletePart>,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object-layer operation: complete_multipart_upload")
    }

    fn get_disks(&self, _pool_idx: i32, _set_idx: i32) -> Result<Vec<Arc<dyn StorageAPI>>> {
        panic!("unexpected object-layer operation: get_disks")
    }

    fn set_drive_counts(&self) -> Vec<i32> {
        panic!("unexpected object-layer operation: set_drive_counts")
    }

    async fn heal_format(&self, _ctx: &Ctx, _dry_run: bool) -> Result<admin_types::HealResultItem> {
        panic!("unexpected object-layer operation: heal_format")
    }

    async fn heal_bucket(&self, _ctx: &Ctx, _bucket: &str, _options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        panic!("unexpected object-layer operation: heal_bucket")
    }

    async fn heal_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _version_id: &str,
        _options: admin_types::HealOpts,
    ) -> (admin_types::HealResultItem, Option<Error>) {
        panic!("unexpected object-layer operation: heal_object")
    }

    async fn heal_objects(
        &self,
        _ctx: &Ctx,
        _scope: BucketPrefix<'_>,
        _options: admin_types::HealOpts,
        _f: HealObjectFn,
    ) -> Result<()> {
        panic!("unexpected object-layer operation: heal_objects")
    }

    async fn check_abandoned_parts(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: admin_types::HealOpts,
    ) -> Result<()> {
        panic!("unexpected object-layer operation: check_abandoned_parts")
    }

    async fn health(&self, _ctx: &Ctx, _options: HealthOptions) -> HealthResult {
        self.health.clone()
    }

    async fn put_object_metadata(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object-layer operation: put_object_metadata")
    }

    async fn decom_tiered_object(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _file_info: FileInfo,
        _options: ObjectOptions,
    ) -> Result<()> {
        panic!("unexpected object-layer operation: decom_tiered_object")
    }

    async fn put_object_tags(
        &self,
        _ctx: &Ctx,
        _object: ObjectRef<'_>,
        _tags: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object-layer operation: put_object_tags")
    }

    async fn get_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<Option<tags::Tags>> {
        panic!("unexpected object-layer operation: get_object_tags")
    }

    async fn delete_object_tags(
        &self,
        _ctx: &Ctx,
        _bucket: &str,
        _object: &str,
        _options: ObjectOptions,
    ) -> Result<ObjectInfo> {
        panic!("unexpected object-layer operation: delete_object_tags")
    }
}

fn disk(name: &str, state: &str) -> admin_types::Disk {
    admin_types::Disk {
        endpoint: name.into(),
        drive_path: format!("/data/{name}"),
        state: state.into(),
        total_space: 1024,
        used_space: 256,
        available_space: 768,
        ..Default::default()
    }
}

fn app_with_storage(usage: Option<&'static [u8]>) -> &'static AppState {
    let app = Box::leak(Box::new(AppState::new()));
    app.infra.objects.svc_set(Some(Arc::new(MetricsObjectLayer {
        storage: StorageInfo {
            disks: vec![
                disk("primary", admin_types::DRIVE_STATE_OK),
                disk("replacement", admin_types::DRIVE_STATE_UNFORMATTED),
                disk("missing", admin_types::DRIVE_STATE_OFFLINE),
            ],
            backend: admin_types::BackendInfo { standard_sc_parity: 2, rrsc_parity: 1, ..Default::default() },
        },
        health: HealthResult { healthy: true, write_quorum: 3, ..Default::default() },
        usage,
        sys_dirs: SysDirs::standard(),
    })));
    app
}

#[tokio::test]
async fn disk_reports_keep_offline_drives_and_apply_the_endpoint_filter() {
    let app = app_with_storage(None);
    let all = collect_local_disks_metrics(&app.infra, &HashSet::new()).await;
    assert_eq!(all.len(), 3);
    assert_eq!((all["primary"].n_disks, all["primary"].offline), (1, 0));
    assert_eq!((all["missing"].n_disks, all["missing"].offline), (1, 1));
    assert_eq!(all["replacement"].offline, 0);

    let selection = HashSet::from(["replacement".to_string()]);
    let filtered = collect_local_disks_metrics(&app.infra, &selection).await;
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered["replacement"].n_disks, 1);
}

#[test]
fn v3_caches_report_live_storage_and_decode_the_last_usage_scan() {
    let scan = br#"{"lastUpdate":"2026-11-01T00:00:00Z","bucketsSizes":{"photos":512}}"#;
    let app = app_with_storage(Some(scan));
    let storage = new_cluster_storage_info_cache(&app.infra).get_value().unwrap();
    assert_eq!(storage.total_drives, 3);
    assert_eq!(storage.offline_drives, 1);
    assert_eq!(new_e_set_health_result_cache(&app.infra).get_value().unwrap().write_quorum, 3);

    let usage = new_data_usage_info_cache(&app.infra).get_value().unwrap();
    assert!(!usage.last_update.is_zero());
    assert_eq!(usage.buckets_usage["photos"].size, 512);
    let malformed = app_with_storage(Some(b"{truncated"));
    assert!(new_data_usage_info_cache(&malformed.infra).get_value().is_err());
}

#[tokio::test]
async fn v2_collectors_report_cluster_quorum_and_local_drive_parity() {
    let app = app_with_storage(None);
    let metrics = get_cluster_health_metrics(app, MetricsGroupOpts::default()).get_value().await;
    assert!(metrics.iter().any(|metric| metric.description.name == "quorum" && metric.value == 3.0));
    assert!(metrics.iter().any(|metric| metric.description.name == "status" && metric.value == 1.0));

    let storage = get_cluster_storage_metrics(app, MetricsGroupOpts::default()).get_value().await;
    assert_eq!(storage.len(), 7);
    assert!(storage.iter().any(|metric| metric.description.name == "offline_total" && metric.value == 1.0));

    let local = get_local_storage_metrics(app, MetricsGroupOpts::default()).get_value().await;
    assert!(local.iter().any(|metric| metric.description.name == "standard_parity" && metric.value == 2.0));
    assert!(local.iter().any(|metric| metric.description.name == "rrs_parity" && metric.value == 1.0));
}

#[tokio::test]
async fn v2_cluster_health_marks_a_cluster_without_quorum_unhealthy() {
    let app = app_with_storage(None);
    app.infra.objects.svc_set(Some(Arc::new(MetricsObjectLayer {
        storage: StorageInfo::default(),
        health: HealthResult { healthy: false, write_quorum: 4, ..Default::default() },
        usage: None,
        sys_dirs: SysDirs::standard(),
    })));
    let metrics = get_cluster_health_metrics(app, MetricsGroupOpts::default()).get_value().await;
    assert!(metrics.iter().any(|metric| metric.description.name == "quorum" && metric.value == 4.0));
    assert!(metrics.iter().any(|metric| metric.description.name == "status" && metric.value == 0.0));
}

#[tokio::test(start_paused = true)]
async fn resource_collection_refreshes_the_drive_snapshot_and_stops_on_cancellation() {
    use crate::{MEM_SUBSYSTEM, TOTAL_METRIC, collect_resource_metrics_every};
    use std::time::Duration;

    let app = app_with_storage(None);
    *app.cells.rt.srv_addr.write() = "metrics-node:9000".into();
    *app.infra.internode_interface.write() = "lo".into();
    let ctx = Ctx::background().child();
    let interval = Duration::from_secs(10);
    let worker = tokio::spawn({
        let ctx = ctx.clone();
        async move { collect_resource_metrics_every(app, &ctx, interval).await }
    });
    let memory_samples = || {
        app.tele.resource_metrics_map.read().get(&MEM_SUBSYSTEM)
            .and_then(|metrics| metrics.values().find(|metric| metric.name == TOTAL_METRIC))
            .map_or(0, |metric| metric.count)
    };

    tokio::task::yield_now().await;
    assert_eq!(memory_samples(), 1);
    assert!(app.tele.latest_drive_stats.read().contains_key("primary"));
    tokio::time::advance(interval).await;
    tokio::task::yield_now().await;
    assert_eq!(memory_samples(), 2);

    ctx.cancel();
    worker.await.unwrap();
    assert_eq!(memory_samples(), 2);
}

#[test]
fn v3_cluster_health_distinguishes_raw_capacity_from_data_shards() {
    let app = Box::leak(Box::new(AppState::new()));
    app.notify.notification_sys.svc_set(Some(Arc::new(crate::NoPeers)));
    let mut disks = vec![
        disk("data-0", admin_types::DRIVE_STATE_OK),
        disk("data-1", admin_types::DRIVE_STATE_OK),
        disk("parity-0", admin_types::DRIVE_STATE_OK),
        admin_types::Disk { state: admin_types::DRIVE_STATE_OFFLINE.into(), ..Default::default() },
    ];
    for (index, disk) in disks.iter_mut().enumerate() {
        disk.disk_index = index as i64;
    }
    app.infra.objects.svc_set(Some(Arc::new(MetricsObjectLayer {
        storage: StorageInfo {
            disks,
            backend: admin_types::BackendInfo { standard_sc_data: vec![2], standard_sc_parity: 2, ..Default::default() },
        },
        health: HealthResult::default(),
        usage: None,
        sys_dirs: SysDirs::standard(),
    })));
    let groups = crate::new_metric_groups(app);
    let samples = groups.mg_map[&crate::CollectorPath("/cluster/health")].collect_samples();
    for (name, expected) in [
        ("drives_count", 4.0), ("drives_online_count", 3.0), ("drives_offline_count", 1.0),
        ("capacity_raw_total_bytes", 3_072.0), ("capacity_raw_free_bytes", 2_304.0),
        ("capacity_usable_total_bytes", 2_048.0), ("capacity_usable_free_bytes", 1_536.0),
    ] {
        let metric = format!("s3lite_cluster_health_{name}");
        assert_eq!(samples.iter().find(|sample| sample.name == metric).unwrap().value, expected, "{name}");
    }
}

#[test]
fn v3_drive_group_gets_its_capacity_from_the_local_object_layer() {
    let app = app_with_storage(None);
    let groups = crate::new_metric_groups(app);
    let samples = groups.mg_map[&crate::CollectorPath("/system/drive")].collect_samples();
    let total = samples.iter().find(|sample| {
        sample.name == "s3lite_system_drive_total_bytes"
            && sample.labels.iter().any(|(key, value)| key == "drive" && value == "/data/primary")
    }).unwrap();
    assert_eq!(total.value, 1_024.0);
}

#[test]
fn legacy_storage_exports_capacity_with_the_drive_path_label() {
    let app = app_with_storage(None);
    let mut samples = Vec::new();
    storage_metrics_prometheus(app, &mut samples);
    let used = samples.iter().find(|sample| {
        sample.name.ends_with("storage_used")
            && sample.labels.iter().any(|(name, value)| name == "disk" && value == "/data/primary")
    }).unwrap();
    assert_eq!(used.value, 256.0);
}
