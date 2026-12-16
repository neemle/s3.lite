use anyhow::Result;
use crate::{FormatPool, ObjectLayerDeps, connect_endpoint, load_formats_when_ready, wait_for_format_erasure};
use s3lite_erasure::env::{EngineHost, StorageOpts};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{Endpoint, Endpoints, StorageError, new_endpoint};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use super::memory_drive_tests::MemoryDrive;

struct RefusingDrives {
    calls: Mutex<Vec<(String, bool, bool)>>,
    error: StorageError,
}

impl EngineHost for RefusingDrives {
    fn new_storage_api(&self, endpoint: Endpoint, options: StorageOpts) -> Result<Arc<dyn StorageAPI>> {
        self.calls.lock().unwrap().push((endpoint.path.clone(), options.clean_up, options.health_check));
        Err(self.error.clone().into())
    }
}

#[tokio::test]
async fn boot_reports_a_fatal_drive_layout_error_after_requesting_cleanup_and_health_checks() {
    let drive_paths = ["/drive-a", "/drive-b", "/drive-c", "/drive-d"];
    let endpoints = Endpoints(drive_paths.iter().map(|path| new_endpoint(path).unwrap()).collect());
    let factory = Arc::new(RefusingDrives { calls: Mutex::default(), error: StorageError::DiskNotDir });
    let mut deps = ObjectLayerDeps::standalone();
    Arc::get_mut(&mut deps).unwrap().engine = factory.clone();
    let pool = FormatPool {
        first_disk: true,
        endpoints: &endpoints,
        pool_count: 1,
        set_count: 1,
        set_drive_count: 4,
        deployment_id: "",
    };

    let failure = wait_for_format_erasure(&deps, &pool).await.err().unwrap();
    assert!(s3lite_errkit::has(&failure, &StorageError::DiskNotDir));
    let expected = drive_paths.map(|path| (path.to_string(), true, true));
    assert_eq!(*factory.calls.lock().unwrap(), expected);
}

#[tokio::test]
async fn a_reconnecting_drive_is_probed_without_cleanup_or_monitoring() {
    let factory = RefusingDrives { calls: Mutex::default(), error: StorageError::DiskNotFound };
    let endpoint = new_endpoint("/drive-b").unwrap();
    let failure = connect_endpoint(endpoint, &factory).await.err().unwrap();
    assert!(s3lite_errkit::has(&failure, &StorageError::DiskNotFound));
    assert_eq!(*factory.calls.lock().unwrap(), [("/drive-b".into(), false, false)]);
}

struct MemoryFactory {
    drives: Vec<Arc<MemoryDrive>>,
    opens: Mutex<Vec<(String, bool, bool)>>,
    app: &'static crate::AppState,
    reject_tracker_save: AtomicBool,
    open_errors: Mutex<std::collections::HashMap<String, StorageError>>,
    refuse_health_open: AtomicBool,
}

#[async_trait::async_trait]
impl EngineHost for MemoryFactory {
    fn new_storage_api(&self, endpoint: Endpoint, options: StorageOpts) -> Result<Arc<dyn StorageAPI>> {
        self.opens.lock().unwrap().push((endpoint.path.clone(), options.clean_up, options.health_check));
        if let Some(error) = self.open_errors.lock().unwrap().get(&endpoint.path) {
            return Err(error.clone().into());
        }
        if options.health_check && self.refuse_health_open.load(Ordering::SeqCst) {
            return Err(StorageError::DiskNotFound.into());
        }
        self.drives.iter().find(|drive| drive.endpoint == endpoint)
            .map(|drive| drive.clone() as Arc<dyn StorageAPI>).ok_or_else(|| StorageError::DiskNotFound.into())
    }

    async fn save_healing_tracker(&self, ctx: &s3lite_ctx::Ctx, tracker: &mut s3lite_ports::cmd::HealingTracker) -> Result<()> {
        use crate::HealingTrackerPersist;
        if self.reject_tracker_save.load(Ordering::SeqCst) {
            return Err(StorageError::DiskAccessDenied.into());
        }
        tracker.save(self.app, ctx).await
    }
}

fn boot_fixture() -> (Arc<MemoryFactory>, Arc<ObjectLayerDeps>, Endpoints) {
    let endpoints = Endpoints(["/drive-a", "/drive-b", "/drive-c", "/drive-d"]
        .into_iter().map(|path| new_endpoint(path).unwrap()).collect());
    memory_factory(endpoints)
}

fn memory_factory(endpoints: Endpoints) -> (Arc<MemoryFactory>, Arc<ObjectLayerDeps>, Endpoints) {
    memory_factory_over(endpoints, ObjectLayerDeps::standalone())
}

fn memory_factory_over(endpoints: Endpoints, mut deps: Arc<ObjectLayerDeps>) -> (Arc<MemoryFactory>, Arc<ObjectLayerDeps>, Endpoints) {
    let drives = endpoints.iter().map(|endpoint| Arc::new(MemoryDrive::with_endpoint(endpoint.clone()))).collect();
    let factory = Arc::new(MemoryFactory { drives, opens: Mutex::default(), app: deps.app, reject_tracker_save: AtomicBool::new(false), open_errors: Mutex::default(), refuse_health_open: AtomicBool::new(false) });
    Arc::get_mut(&mut deps).unwrap().engine = factory.clone();
    (factory, deps, endpoints)
}

fn format_pool(endpoints: &Endpoints, first_disk: bool) -> FormatPool<'_> {
    FormatPool {
        first_disk,
        endpoints,
        pool_count: 1,
        set_count: 1,
        set_drive_count: endpoints.len(),
        deployment_id: "",
    }
}

async fn sets_during_a_drive_outage() -> (s3lite_ctx::Ctx, Arc<crate::ErasureSets>) {
    let endpoints = Endpoints(["/drive-a", "/drive-b", "/drive-c", "/drive-d"]
        .into_iter().map(|path| new_endpoint(path).unwrap()).collect());
    sets_without_live_drives(ObjectLayerDeps::standalone(), endpoints, 1).await
}

pub(crate) async fn sets_without_live_drives(
    deps: Arc<ObjectLayerDeps>, endpoints: Endpoints, set_count: usize,
) -> (s3lite_ctx::Ctx, Arc<crate::ErasureSets>) {
    use crate::{ErasureSetsInit, new_erasure_sets};
    use s3lite_types::cmd::PoolEndpoints;

    let (_, deps, endpoints) = memory_factory_over(endpoints, deps);
    deps.app.cells.rt.is_testing.store(true, Ordering::SeqCst);
    let layout = FormatPool { set_count, set_drive_count: endpoints.len() / set_count, ..format_pool(&endpoints, true) };
    let (disks, format) = wait_for_format_erasure(&deps, &layout).await.unwrap();
    let drives_per_set = layout.set_drive_count;
    let pool = PoolEndpoints { endpoints, set_count, drives_per_set, ..Default::default() };
    let init = ErasureSetsInit { endpoints: pool, storage_disks: disks, format, default_parity_count: 2, pool_index: 0 };
    let ctx = s3lite_ctx::Ctx::background();
    let sets = new_erasure_sets(&ctx, init, deps).await;
    for disks in sets.erasure_disks.write().iter_mut() {
        disks.fill(None);
    }
    (ctx, sets)
}

// The reference server does not start on a deployment id that is no UUID.
#[tokio::test]
#[should_panic(expected = "uuid.MustParse")]
async fn a_deployment_id_that_is_no_uuid_stops_the_start() {
    use crate::{ErasureSetsInit, new_erasure_sets};
    use s3lite_types::cmd::PoolEndpoints;

    let (_, deps, endpoints) = boot_fixture();
    deps.app.cells.rt.is_testing.store(true, Ordering::SeqCst);
    let (disks, mut format) = wait_for_format_erasure(&deps, &format_pool(&endpoints, true)).await.unwrap();
    format.format_meta_v1.id = "not-a-uuid".to_string();
    let pool = PoolEndpoints { endpoints, set_count: 1, drives_per_set: 4, ..Default::default() };
    let init = ErasureSetsInit { endpoints: pool, storage_disks: disks, format, default_parity_count: 2, pool_index: 0 };
    new_erasure_sets(&s3lite_ctx::Ctx::background(), init, deps).await;
}

fn inline_body(ctx: &s3lite_ctx::Ctx, data: &'static [u8]) -> crate::PutObjReader {
    use crate::internal::hash;

    let size = data.len() as i64;
    let source = hash::PlainReader(Box::new(std::io::Cursor::new(data)));
    let reader = hash::new_reader(ctx, Box::new(source), hash::Options { size, actual_size: size, ..Default::default() }).unwrap();
    crate::new_put_obj_reader(Arc::new(reader))
}

#[tokio::test]
async fn object_read_and_write_return_quorum_failures_when_the_hashed_set_loses_its_drives() {
    use crate::{InsufficientWriteQuorum, ObjectIO, is_err_read_quorum};
    use s3lite_ports::ports::object::{ObjectRef, ReadRequest};

    let (ctx, sets) = sets_during_a_drive_outage().await;
    let object = ObjectRef::new("photos", "archive/scan.png");
    assert_eq!(sets.get_hashed_set_index(object.object), 0);
    assert!(Arc::ptr_eq(&sets.get_hashed_set(object.object), &sets.sets[0]));
    assert_eq!(sets.set_drive_count(), 4);
    let request = ReadRequest { rs: None, headers: Default::default() };
    let layer: &dyn ObjectIO = sets.as_ref();
    let token = ctx.to_token();
    let get = layer.get_object_n_info(&token, object, request, Default::default()).await.err().unwrap();
    assert!(is_err_read_quorum(&get), "{get:?}");
    let info = sets.get_object_info(&ctx, object.bucket, object.object, Default::default()).await.unwrap_err();
    assert!(is_err_read_quorum(&info), "{info:?}");
    let (_, full_info_error) = sets.get_object_info_full(&ctx, object.bucket, object.object, Default::default()).await;
    assert!(is_err_read_quorum(&full_info_error.unwrap()));
    let mut body = inline_body(&ctx, b"original scan");
    let put = layer.put_object(&token, object, &mut body, Default::default()).await.unwrap_err();
    let quorum = s3lite_errkit::find::<_, InsufficientWriteQuorum>(&put).unwrap_or_else(|| panic!("{put:?}"));
    assert_eq!((&*quorum.bucket, &*quorum.object), (object.bucket, object.object));
    assert_eq!(layer.store_sys_dirs().meta(), sets.deps.sys.meta());
    ctx.cancel();
}

#[tokio::test]
async fn multipart_lookup_methods_preserve_the_failure_for_the_same_upload_during_an_outage() {
    use crate::{ErasureObjectsErasureMultipart4, is_err_read_quorum};
    use s3lite_ports::ports::object::{ListUploadsArgs, PartRef, PartsPage, UploadRef};
    use s3lite_time::Timestamp;

    let (ctx, sets) = sets_during_a_drive_outage().await;
    let (upload_id, _) = sets.sets[0].new_upload_id("photos", "archive/scan.png", Timestamp::now());
    let upload = UploadRef::new("photos", "archive/scan.png", &upload_id);
    let lookup = sets.get_multipart_info(upload, Default::default()).await.err().unwrap();
    let mut body = inline_body(&ctx, b"part data");
    let part = PartRef { upload, part_id: 1 };
    let put = sets.put_object_part(part, &mut body, Default::default()).await.err().unwrap();
    let page = PartsPage { part_number_marker: 0, max_parts: 100 };
    let parts = sets.list_object_parts(upload, page, Default::default()).await.err().unwrap();
    let abort = sets.abort_multipart_upload(upload, Default::default()).await.unwrap_err();
    let completed_part = crate::CompletePart { part_number: 1, e_tag: "1bc29b36f623ba82aaf6724fd3b16718".into(), ..Default::default() };
    let complete = sets.complete_multipart_upload(upload, vec![completed_part], Default::default()).await.unwrap_err();
    for error in [lookup, put, parts, abort, complete] {
        assert!(is_err_read_quorum(&error), "{error:?}");
    }
    let create = sets.new_multipart_upload(&ctx, upload.bucket, upload.object, Default::default()).await.err().unwrap();
    assert!(s3lite_errkit::find::<_, crate::InsufficientWriteQuorum>(&create).is_some(), "{create:?}");

    let listing = ListUploadsArgs { bucket: upload.bucket, prefix: upload.object, key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 100 };
    let visible = sets.list_multipart_uploads(listing).await.unwrap();
    let exact = sets.list_multipart_uploads_exact(&ctx, upload.bucket, upload.object).await.unwrap();
    assert_eq!(visible.prefix, exact.prefix);
    assert!(visible.uploads.is_empty() && exact.uploads.is_empty());
    ctx.cancel();
}

#[tokio::test]
async fn set_deletes_distinguish_purges_from_best_effort_prefixes_and_bulk_results() {
    use crate::{NotImplemented, ObjectOptions};
    use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};

    let (ctx, sets) = sets_during_a_drive_outage().await;
    let purge = ObjectOptions { delete_all_versions: true, ..Default::default() };
    let error = sets.delete_object(&ctx, "photos", "archive/scan.png", purge).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, NotImplemented>(&error).is_some());

    let prefix = ObjectOptions { delete_prefix: true, ..Default::default() };
    let info = sets.delete_object(&ctx, "photos", "archive/", prefix).await.unwrap();
    assert!(info.name.is_empty());
    sets.delete_prefix(&ctx, "photos", "archive/").await.unwrap();

    let ordinary = sets.delete_object(&ctx, "photos", "archive/scan.png", Default::default()).await.unwrap_err();
    assert!(crate::is_err_read_quorum(&ordinary) || s3lite_errkit::find::<_, crate::InsufficientWriteQuorum>(&ordinary).is_some(), "{ordinary:?}");
    let prefix_object = ObjectOptions { delete_prefix: true, delete_prefix_object: true, ..Default::default() };
    let marker = sets.delete_object(&ctx, "photos", "archive/", prefix_object).await.unwrap();
    assert!(marker.name.is_empty());
    let names = ["archive/scan.png", "archive/photo.jpg"];
    let to_delete = names.iter().map(|name| ObjectToDelete {
        object_v: ObjectV { object_name: (*name).into(), ..Default::default() }, ..Default::default()
    }).collect();
    let (deleted, failures) = sets.delete_objects(&ctx, "photos", to_delete, Default::default()).await;
    assert_eq!(deleted.iter().map(|item| item.object_name.as_str()).collect::<Vec<_>>(), names);
    assert!(failures.iter().all(Option::is_some));
    ctx.cancel();
}

#[tokio::test]
async fn copy_with_a_supplied_body_reaches_the_destination_set_write_quorum() {
    use crate::{InsufficientWriteQuorum, ObjectInfo};
    use s3lite_ports::ports::object::CopySpec;
    use s3lite_types::domain::types::RequestError;

    let (ctx, sets) = sets_during_a_drive_outage().await;
    let spec_for = |src_info| CopySpec {
        src_bucket: "photos", src_object: "archive/scan.png", dst_bucket: "backup", dst_object: "scan.png",
        src_info, src_opts: Default::default(), dst_opts: Default::default(),
    };
    let missing_body = sets.copy_object(spec_for(ObjectInfo::default())).await.unwrap_err();
    assert!(s3lite_errkit::has(&missing_body, &RequestError::InvalidArgument));
    let data = inline_body(&ctx, b"original scan");
    let src_info = ObjectInfo { put_obj_reader: Some(Arc::new(data)), ..Default::default() };
    let error = sets.copy_object(spec_for(src_info)).await.unwrap_err();
    let quorum = s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).unwrap_or_else(|| panic!("{error:?}"));
    assert_eq!((&*quorum.bucket, &*quorum.object), ("backup", "scan.png"));
    ctx.cancel();
}

#[tokio::test]
async fn metadata_copy_uses_the_source_quorum_only_when_its_version_can_be_updated_in_place() {
    use crate::{InsufficientWriteQuorum, ObjectInfo, ObjectOptions, is_err_read_quorum};
    use s3lite_ports::ports::object::CopySpec;

    let endpoints = Endpoints((0..8).map(|index| new_endpoint(&format!("/archive-drive-{index}")).unwrap()).collect());
    let (ctx, sets) = sets_without_live_drives(ObjectLayerDeps::standalone(), endpoints, 2).await;
    let key = "archive/original.png";
    let other_key = (0..32).map(|index| format!("archive/copy-{index}.png"))
        .find(|candidate| sets.get_hashed_set_index(candidate) != sets.get_hashed_set_index(key)).unwrap();
    let same_version = CopySpec {
        src_bucket: "photos", src_object: key, dst_bucket: "photos", dst_object: key,
        src_info: ObjectInfo { metadata_only: true, ..Default::default() },
        src_opts: Default::default(), dst_opts: Default::default(),
    };
    let metadata_failure = sets.copy_object(same_version).await.unwrap_err();
    assert!(is_err_read_quorum(&metadata_failure), "{metadata_failure:?}");

    let copy_using_stream = |destination, source_version: String| CopySpec {
        src_bucket: "photos", src_object: key, dst_bucket: "photos", dst_object: destination,
        src_info: ObjectInfo { metadata_only: true, put_obj_reader: Some(Arc::new(inline_body(&ctx, b"original data"))), ..Default::default() },
        src_opts: ObjectOptions { version_id: source_version, ..Default::default() }, dst_opts: Default::default(),
    };
    for spec in [copy_using_stream(other_key.as_str(), String::new()), copy_using_stream(key, uuid::Uuid::new_v4().to_string())] {
        let destination = spec.dst_object;
        let error = sets.copy_object(spec).await.unwrap_err();
        let quorum = s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).unwrap_or_else(|| panic!("{error:?}"));
        assert_eq!(quorum.object, destination);
    }
    ctx.cancel();
}

#[tokio::test]
async fn legacy_metadata_copy_uses_the_content_write_even_for_the_same_version() {
    use crate::{InsufficientWriteQuorum, ObjectInfo, ObjectOptions};
    use s3lite_ports::ports::object::CopySpec;

    let (ctx, sets) = sets_during_a_drive_outage().await;
    let (bucket, key) = ("photos", "archive/legacy-scan.png");
    let existing = "266cf04a-a1b2-42e8-9ac6-46fcec37d658";
    for (source_version, destination_version, versioned) in [
        ("", "", false),
        (existing, existing, true),
        (existing, "14ffeff0-1ac8-4d67-b273-e49cbcc34c27", true),
    ] {
        let error = sets.copy_object(CopySpec {
            src_bucket: bucket,
            src_object: key,
            dst_bucket: bucket,
            dst_object: key,
            src_info: ObjectInfo {
                legacy: true, metadata_only: true,
                put_obj_reader: Some(Arc::new(inline_body(&ctx, b"original scan"))),
                ..Default::default()
            },
            src_opts: ObjectOptions { version_id: source_version.into(), ..Default::default() },
            dst_opts: ObjectOptions { version_id: destination_version.into(), versioned, ..Default::default() },
        }).await.unwrap_err();
        let quorum = s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error)
            .unwrap_or_else(|| panic!("legacy copy of {source_version:?} did not reach the content write: {error:#}"));
        assert_eq!((quorum.bucket.as_str(), quorum.object.as_str()), (bucket, key));
    }
    ctx.cancel();
}

#[tokio::test]
async fn metadata_operations_propagate_quorum_failures_and_transition_reports_an_unknown_tier() {
    use crate::{FileInfo, InsufficientWriteQuorum, ObjectOptions, admin_types, is_err_read_quorum};
    use s3lite_ports::ports::object::ObjectRef;

    let (ctx, sets) = sets_during_a_drive_outage().await;
    let object = ObjectRef::new("photos", "archive/scan.png");
    let metadata = sets.put_object_metadata(&ctx, object.bucket, object.object, Default::default()).await.unwrap_err();
    let get_tags = sets.get_object_tags(&ctx, object.bucket, object.object, Default::default()).await.err().unwrap();
    let put_tags = sets.put_object_tags(object, "retention=archive", Default::default()).await.unwrap_err();
    for error in [metadata, get_tags, put_tags] {
        assert!(is_err_read_quorum(&error), "{error:?}");
    }
    let copy_in_rebalance = sets.decom_tiered_object(object, FileInfo::default(), Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&copy_in_rebalance).is_some(), "{copy_in_rebalance:?}");
    let mut transition = ObjectOptions::default();
    transition.transition.tier = "COLD".into();
    sets.deps.app.tiers.tier_config_mgr.svc_set(Some(Arc::new(NoConfiguredTiers)));
    let missing_tier = sets.transition_object(&ctx, object.bucket, object.object, transition).await.unwrap_err();
    assert!(missing_tier.to_string().contains("tier"), "{missing_tier:?}");
    let preflight = admin_types::HealOpts { remove: true, dry_run: true, ..Default::default() };
    sets.check_abandoned_parts(&ctx, object.bucket, object.object, preflight.clone()).await.unwrap();
    assert!(sets.heal_object(&ctx, object, "", preflight).await.is_err());
    ctx.cancel();
}

struct NoConfiguredTiers;

s3lite_service_core::impl_hub_any!(NoConfiguredTiers);

#[async_trait::async_trait]
impl crate::TierLookup for NoConfiguredTiers {
    fn empty(&self) -> bool { true }
    fn tier_type(&self, _: &str) -> String { String::new() }
    fn list_tiers(&self) -> Vec<crate::admin_types::TierConfig> { Vec::new() }
    fn is_tier_valid(&self, _: &str) -> bool { false }
    async fn get_driver(&self, _: &s3lite_ctx::Ctx, tier: &str) -> Result<Arc<dyn s3lite_ports::ports::tier::WarmBackend>> {
        Err(anyhow::anyhow!("unknown tier {tier}"))
    }
}

#[async_trait::async_trait]
impl crate::TierConfigEditing for NoConfiguredTiers {
    async fn add_entry(&self, _: &s3lite_ctx::Ctx, _: crate::admin_types::TierConfig, _: bool) -> Result<()> { panic!("unexpected tier addition") }
    async fn edit(&self, _: &s3lite_ctx::Ctx, _: &str, _: crate::admin_types::TierCreds) -> Result<()> { panic!("unexpected tier edit") }
    async fn remove_entries(&self, _: &s3lite_ctx::Ctx, _: &str, _: bool) -> Result<()> { panic!("unexpected tier removal") }
    async fn verify(&self, _: &s3lite_ctx::Ctx, _: &str) -> Result<()> { panic!("unexpected tier verification") }
    async fn save(&self, _: &s3lite_ctx::Ctx, _: &dyn crate::ObjectLayer) -> Result<()> { panic!("unexpected tier save") }
}

#[async_trait::async_trait]
impl crate::TierConfigReloading for NoConfiguredTiers {
    async fn reload(&self, _: &s3lite_ctx::Ctx, _: &dyn crate::ObjectLayer) -> Result<()> { panic!("unexpected tier reload") }
    fn refreshed_at(&self) -> s3lite_time::Timestamp { panic!("unexpected refresh status") }
    async fn initialize(self: Arc<Self>, _: &s3lite_ctx::Ctx, _: Arc<dyn crate::ObjectLayer>) -> Result<()> { panic!("unexpected tier initialization") }
}

#[tokio::test(start_paused = true)]
async fn cleanup_loops_release_their_set_and_the_reload_receiver_on_node_shutdown() {
    use std::time::Duration;

    let (ctx, sets) = sets_during_a_drive_outage().await;
    let (changed, receiver) = &*sets.deps.infra.stale_uploads_cleanup_interval_changed_ch;
    let receiver = receiver.clone();
    tokio::task::yield_now().await;
    assert!(receiver.try_lock().is_err());
    changed.send(()).await.unwrap();
    tokio::time::sleep(Duration::from_secs(6 * 3600 + 1)).await;
    assert_eq!(changed.capacity(), 1);
    ctx.cancel();
    assert!(tokio::time::timeout(Duration::from_secs(1), receiver.lock()).await.is_ok());
    tokio::task::yield_now().await;
    assert_eq!(Arc::strong_count(&sets), 1);
}

#[tokio::test]
async fn format_boot_writes_each_drive_identity_and_reopens_the_same_layout() {
    let (factory, deps, endpoints) = boot_fixture();
    let (_, first) = wait_for_format_erasure(&deps, &format_pool(&endpoints, true)).await.unwrap();
    assert_eq!(deps.node.deployment_id(), first.format_meta_v1.id);
    let saved_ids: Vec<_> = factory.drives.iter().map(|drive| drive.get_disk_id().unwrap()).collect();
    assert_eq!(saved_ids, first.erasure.sets[0]);

    let (reopened, format) = wait_for_format_erasure(&deps, &format_pool(&endpoints, false)).await.unwrap();
    assert_eq!(reopened.iter().flatten().count(), 4);
    assert_eq!(format.format_meta_v1.id, first.format_meta_v1.id);
    assert_eq!(format.erasure.sets, first.erasure.sets);
    assert_eq!(factory.opens.lock().unwrap().len(), 8);
}

#[tokio::test]
async fn reconnect_reopens_only_a_drive_whose_format_was_read() {
    let (factory, deps, endpoints) = boot_fixture();
    let endpoint = factory.drives[0].endpoint.clone();
    let failure = connect_endpoint(endpoint.clone(), &*factory).await.err().unwrap();
    assert!(s3lite_errkit::has(&failure, &StorageError::UnformattedDisk));
    assert!(failure.to_string().contains(&endpoint.string()));
    assert_eq!(factory.drives[0].closes.load(Ordering::SeqCst), 1);
    assert_eq!(factory.opens.lock().unwrap().len(), 1);

    wait_for_format_erasure(&deps, &format_pool(&endpoints, true)).await.unwrap();
    factory.opens.lock().unwrap().clear();
    let (drive, format) = connect_endpoint(endpoint.clone(), &*factory).await.unwrap();
    assert_eq!(drive.endpoint(), endpoint);
    assert_eq!(format.erasure.this, drive.get_disk_id().unwrap());
    assert_eq!(factory.drives[0].closes.load(Ordering::SeqCst), 2);
    let opens = factory.opens.lock().unwrap();
    assert_eq!((opens[0].1, opens[0].2), (false, false));
    assert_eq!((opens[1].1, opens[1].2), (true, true));
    drop(opens);

    factory.refuse_health_open.store(true, Ordering::SeqCst);
    let detached = connect_endpoint(endpoint, &*factory).await.err().unwrap();
    assert!(s3lite_errkit::has(&detached, &StorageError::DiskNotFound));
}

#[tokio::test(start_paused = true)]
async fn a_boot_waiting_for_the_first_formatter_honors_the_shutdown_signal() {
    let (factory, deps, endpoints) = boot_fixture();
    let disks: Vec<Option<Arc<dyn StorageAPI>>> = factory.drives.iter().map(|drive| {
        Some(drive.clone() as Arc<dyn StorageAPI>)
    }).collect();
    let stop = async {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        deps.life.os_signal_ch.0.send(2).await.unwrap();
    };
    let pool = format_pool(&endpoints, false);
    let load = load_formats_when_ready(&deps, &pool, &disks, std::time::Instant::now());
    let (outcome, ()) = tokio::join!(load, stop);
    assert!(outcome.unwrap_err().to_string().contains("gracefully stopped"));
    assert!(factory.drives.iter().all(|drive| drive.files.lock().unwrap().is_empty()));
}

#[tokio::test]
async fn format_boot_distinguishes_missing_ids_waiting_for_drives_and_unreadable_disks() {
    use crate::connect_load_init_formats;
    use s3lite_ctx::Ctx;
    use s3lite_types::domain::types::PeerError;

    let (factory, deps, endpoints) = boot_fixture();
    let pool = format_pool(&endpoints, true);
    let (drives, _) = wait_for_format_erasure(&deps, &pool).await.unwrap();
    let ctx = Ctx::background();
    for drive in &factory.drives {
        let volume = deps.sys.meta().to_string();
        let path = "format.json".to_string();
        let bytes = drive.read_all(&ctx, volume.clone(), path.clone()).await.unwrap();
        let mut format = s3lite_erasure::cmd::decode_format_erasure(&bytes).unwrap();
        format.format_meta_v1.id.clear();
        drive.write_all(&ctx, volume, path, s3lite_erasure::cmd::encode_format_erasure(&format)).await.unwrap();
    }
    let no_id = connect_load_init_formats(&deps, false, &drives, &pool).await.unwrap_err();
    assert!(no_id.to_string().contains("deployment ID missing"));

    for drive in &factory.drives[..3] {
        drive.files.lock().unwrap().clear();
    }
    let waiting = connect_load_init_formats(&deps, false, &drives, &pool).await.unwrap_err();
    assert!(s3lite_errkit::has(&waiting, &PeerError::FirstDiskWait));

    for drive in &factory.drives {
        *drive.file_read_error.lock().unwrap() = Some(StorageError::DiskAccessDenied);
    }
    let denied = connect_load_init_formats(&deps, false, &drives, &pool).await.unwrap_err();
    assert!(s3lite_errkit::has(&denied, &StorageError::DiskAccessDenied));
    let stopped = wait_for_format_erasure(&deps, &pool).await.err().unwrap();
    assert!(s3lite_errkit::has(&stopped, &StorageError::DiskAccessDenied));
}

#[tokio::test(start_paused = true)]
async fn a_node_can_cancel_format_retry_after_unavailable_drives_stay_offline() {
    use s3lite_types::cmd::{EndpointServerPools, PoolEndpoints};
    use std::time::{Duration, Instant};

    let (_, deps, endpoints) = boot_fixture();
    *deps.app.cells.rt.endpoints.write() = EndpointServerPools(vec![PoolEndpoints {
        endpoints: endpoints.clone(), set_count: 1, drives_per_set: 4, ..Default::default()
    }]);
    let pool = format_pool(&endpoints, true);
    let disks = vec![None; endpoints.len()];
    let shutdown = async {
        tokio::time::sleep(Duration::from_secs(12)).await;
        deps.life.os_signal_ch.0.send(2).await.unwrap();
    };
    let load = load_formats_when_ready(&deps, &pool, &disks, Instant::now());
    let (result, ()) = tokio::join!(load, shutdown);
    assert!(result.unwrap_err().to_string().contains("gracefully stopped"));
}

#[tokio::test(start_paused = true)]
async fn a_waiting_node_reads_the_layout_as_soon_as_the_first_formatter_publishes_it() {
    use crate::connect_load_init_formats;
    use std::time::{Duration, Instant};

    let (factory, deps, endpoints) = boot_fixture();
    let drives: Vec<Option<Arc<dyn StorageAPI>>> = factory.drives.iter().map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>)).collect();
    let waiting_pool = format_pool(&endpoints, false);
    let first_pool = format_pool(&endpoints, true);
    let wait = load_formats_when_ready(&deps, &waiting_pool, &drives, Instant::now());
    let first = async {
        tokio::time::sleep(Duration::from_millis(2500)).await;
        connect_load_init_formats(&deps, false, &drives, &first_pool).await.unwrap()
    };
    let (waited, published) = tokio::join!(wait, first);
    let waited = waited.unwrap();
    assert_eq!(waited.format_meta_v1.id, published.format_meta_v1.id);
    assert_eq!(waited.erasure.sets, published.erasure.sets);
}

#[tokio::test]
async fn a_set_exposes_all_endpoints_but_retains_only_live_formatted_drives() {
    use crate::{ErasureSetsInit, new_erasure_sets};
    use s3lite_ctx::Ctx;
    use s3lite_types::cmd::PoolEndpoints;

    let (factory, deps, endpoints) = boot_fixture();
    let (mut disks, format) = wait_for_format_erasure(&deps, &format_pool(&endpoints, true)).await.unwrap();
    factory.drives[1].set_disk_id("");
    disks[3] = None;
    let pool = PoolEndpoints { endpoints: endpoints.clone(), set_count: 1, drives_per_set: 4, ..Default::default() };
    let init = ErasureSetsInit { endpoints: pool, storage_disks: disks, format, default_parity_count: 2, pool_index: 0 };

    let ctx = Ctx::background();
    let sets = new_erasure_sets(&ctx, init, deps.clone()).await;
    let set = &sets.sets[0];
    let live: Vec<_> = (set.get_disks)().iter().map(Option::is_some).collect();
    assert_eq!(live, [true, false, true, false]);
    assert_eq!((set.get_endpoints)(), endpoints.0);
    assert_eq!((set.get_endpoint_strings)(), endpoints.iter().map(|endpoint| endpoint.string()).collect::<Vec<_>>());
    let (lockers, owner) = (set.get_lockers)();
    assert_eq!(lockers.len(), 1);
    assert_eq!(owner, deps.node.local_node_name());
    assert_eq!(set.default_parity_count, 2);
    ctx.cancel();
}

#[tokio::test]
async fn distributed_sets_use_registered_local_drives_and_keep_remote_drives() {
    use crate::{ErasureSetsInit, new_erasure_sets};
    use s3lite_ctx::Ctx;
    use s3lite_ports::cmd::DrivePos;
    use s3lite_types::cmd::PoolEndpoints;

    let addresses = ["/drive-a", "/drive-b", "http://archive-2.invalid:9000/drive-a", "http://archive-2.invalid:9000/drive-b"];
    let endpoints = Endpoints(addresses.into_iter().map(|address| new_endpoint(address).unwrap()).collect());
    let (factory, deps, endpoints) = memory_factory(endpoints);
    deps.app.cells.rt.is_testing.store(true, Ordering::SeqCst);
    deps.app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    let (disks, format) = wait_for_format_erasure(&deps, &format_pool(&endpoints, true)).await.unwrap();
    deps.drives.reset(&[(1, 4)]);
    let registered = Arc::new(MemoryDrive::with_endpoint(endpoints[0].clone()));
    registered.set_disk_id(&format.erasure.sets[0][0]);
    let registered: Arc<dyn StorageAPI> = registered;
    deps.drives.register(DrivePos { pool: 0, set: 0, drive: 0 }, &registered, true);

    let pool = PoolEndpoints { endpoints, set_count: 1, drives_per_set: 4, ..Default::default() };
    let init = ErasureSetsInit { endpoints: pool, storage_disks: disks, format, default_parity_count: 2, pool_index: 0 };
    let ctx = Ctx::background();
    let sets = new_erasure_sets(&ctx, init, deps.clone()).await;
    let drives = sets.get_disks(0)();
    assert!(Arc::ptr_eq(drives[0].as_ref().unwrap(), &registered));
    assert_eq!(factory.drives[0].closes.load(Ordering::SeqCst), 1);
    assert!(drives[1].is_none());
    assert!(drives[2..].iter().all(|drive| !drive.as_ref().unwrap().is_local()));
    assert_eq!(sets.get_lockers(0)().0.len(), 2);
    assert!(!sets.legacy());
    let storage = sets.storage_info(&ctx).await;
    assert_eq!(storage.disks.len(), 4);
    assert_eq!(storage.disks.iter().filter(|disk| disk.state == crate::admin_types::DRIVE_STATE_OFFLINE).count(), 1);
    let local_storage = sets.local_storage_info(&ctx, false).await;
    assert_eq!(local_storage.disks.len(), 2);
    assert!(local_storage.disks.iter().all(|disk| disk.local));
    sets.shutdown(&ctx).await.unwrap();
    assert_eq!(registered.get_disk_id().unwrap(), factory.drives[0].get_disk_id().unwrap());
    assert_eq!(factory.drives[2].closes.load(Ordering::SeqCst), 1);
    sets.erasure_disks.write()[0][2] = None;
    sets.connect_disks(false).await;
    assert!(sets.get_disks(0)()[2].as_ref().is_some_and(|drive| !drive.is_local()));
    assert!(deps.drives.get(&factory.drives[2].endpoint.string()).is_none());
    ctx.cancel();
}

#[test]
fn peer_construction_deduplicates_hosts_and_retains_their_pool_memberships() {
    use crate::new_s3_peer_sys;
    use s3lite_types::cmd::{EndpointServerPools, PoolEndpoints};

    let local = new_endpoint("/drive-a").unwrap();
    let remote = new_endpoint("http://archive-2.invalid:9000/drive-a").unwrap();
    let secondary = new_endpoint("http://archive-2.invalid:9000/drive-b").unwrap();
    let with_pool = |endpoint: Endpoint, pool_idx| Endpoint { pool_idx, ..endpoint };
    let topology = EndpointServerPools(vec![
        PoolEndpoints { endpoints: Endpoints(vec![with_pool(local, 0), with_pool(remote, 0)]), ..Default::default() },
        PoolEndpoints { endpoints: Endpoints(vec![with_pool(secondary, 1)]), ..Default::default() },
    ]);
    let deps = ObjectLayerDeps::standalone();
    let peers = new_s3_peer_sys(&topology, &deps);
    assert_eq!(peers.pools_count, 2);
    assert_eq!(peers.peer_clients.len(), 2);
    assert_eq!(peers.peer_clients[0].get_pools(), [0]);
    assert_eq!(peers.peer_clients[1].get_pools(), [0, 1]);
}

#[tokio::test]
async fn format_heal_checks_the_layout_and_only_installs_a_replacement_on_apply() {
    use crate::{ErasureError, ErasureSetsInit, admin_types, new_erasure_sets};
    use s3lite_ctx::Ctx;
    use s3lite_types::cmd::PoolEndpoints;

    let (factory, deps, endpoints) = boot_fixture();
    let (disks, format) = wait_for_format_erasure(&deps, &format_pool(&endpoints, true)).await.unwrap();
    let pool = PoolEndpoints { endpoints, set_count: 1, drives_per_set: 4, ..Default::default() };
    let init = ErasureSetsInit { endpoints: pool, storage_disks: disks, format, default_parity_count: 2, pool_index: 0 };
    let ctx = Ctx::background();
    let sets = new_erasure_sets(&ctx, init, deps.clone()).await;

    let (healthy, error) = sets.heal_format(&ctx, false).await;
    assert!(s3lite_errkit::has(&error.unwrap(), &ErasureError::NoHealRequired));
    assert!(healthy.before.drives.iter().all(|drive| drive.state == admin_types::DRIVE_STATE_OK));

    let replacement = &factory.drives[2];
    replacement.files.lock().unwrap().clear();
    replacement.set_disk_id("");
    let (preview, error) = sets.heal_format(&ctx, true).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(preview.before.drives[2].state, admin_types::DRIVE_STATE_MISSING);
    assert_eq!(preview.after.drives[2].state, admin_types::DRIVE_STATE_MISSING);
    assert!(replacement.files.lock().unwrap().is_empty());
    assert_eq!(replacement.get_disk_id().unwrap(), "");

    let (applied, error) = sets.heal_format(&ctx, false).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(applied.before.drives[2].state, admin_types::DRIVE_STATE_MISSING);
    assert_eq!(applied.after.drives[2].state, admin_types::DRIVE_STATE_OK);
    let registered = deps.drives.via_endpoint(&replacement.endpoint).unwrap();
    assert_eq!(registered.endpoint(), replacement.endpoint);
    assert_eq!(registered.get_disk_id().unwrap(), sets.format.erasure.sets[0][2]);
    assert!(!replacement.files.lock().unwrap().is_empty());
    ctx.cancel();
}

#[tokio::test]
async fn a_replacement_whose_tracker_cannot_be_saved_is_closed_and_left_out_of_the_set() {
    use crate::{ErasureSetsInit, new_erasure_sets};
    use s3lite_ctx::Ctx;
    use s3lite_types::cmd::PoolEndpoints;

    let (factory, deps, endpoints) = boot_fixture();
    let (mut disks, format) = wait_for_format_erasure(&deps, &format_pool(&endpoints, true)).await.unwrap();
    let replacement = &factory.drives[2];
    replacement.files.lock().unwrap().clear();
    replacement.set_disk_id("");
    disks[2] = None;
    let pool = PoolEndpoints { endpoints, set_count: 1, drives_per_set: 4, ..Default::default() };
    let init = ErasureSetsInit { endpoints: pool, storage_disks: disks, format, default_parity_count: 2, pool_index: 0 };
    let ctx = Ctx::background();
    let sets = new_erasure_sets(&ctx, init, deps.clone()).await;

    factory.reject_tracker_save.store(true, Ordering::SeqCst);
    let (report, error) = sets.heal_format(&ctx, false).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(replacement.closes.load(Ordering::SeqCst), 1);
    assert!(sets.get_disks(0)()[2].is_none());
    assert!(deps.drives.via_endpoint(&replacement.endpoint).is_none());
    assert_eq!(report.before.drives[2].state, crate::admin_types::DRIVE_STATE_MISSING);
    assert_eq!(report.after.drives[2].state, crate::admin_types::DRIVE_STATE_MISSING);
    assert!(report.after.drives[2].uuid.is_empty());
    ctx.cancel();
}

#[tokio::test]
async fn a_reconnected_drive_is_installed_at_its_format_position() {
    use crate::{ErasureSetsInit, new_erasure_sets};
    use s3lite_ctx::Ctx;
    use s3lite_types::cmd::PoolEndpoints;

    let (factory, deps, endpoints) = boot_fixture();
    deps.app.cells.rt.is_testing.store(true, Ordering::SeqCst);
    let (mut disks, format) = wait_for_format_erasure(&deps, &format_pool(&endpoints, true)).await.unwrap();
    disks[1] = None;
    let pool = PoolEndpoints { endpoints, set_count: 1, drives_per_set: 4, ..Default::default() };
    let init = ErasureSetsInit { endpoints: pool, storage_disks: disks, format, default_parity_count: 2, pool_index: 0 };
    let ctx = Ctx::background();
    let sets = new_erasure_sets(&ctx, init, deps.clone()).await;
    factory.opens.lock().unwrap().clear();

    sets.connect_disks(false).await;
    assert!(sets.last_connect_disks_op_time.lock().is_some());
    assert_eq!(*factory.opens.lock().unwrap(), [
        ("/drive-b".into(), false, false),
        ("/drive-b".into(), true, true),
    ]);
    let disk = sets.get_disks(0)()[1].take().unwrap();
    assert_eq!(disk.endpoint(), factory.drives[1].endpoint);
    assert!(Arc::ptr_eq(&disk, &deps.drives.via_endpoint(&disk.endpoint()).unwrap()));

    // The drive was still online in the snapshot and went offline before it was checked again.
    *factory.drives[1].online_samples.lock().unwrap() = [true, false].into();
    let previous_closes = factory.drives[1].closes.load(Ordering::SeqCst);
    sets.connect_disks(false).await;
    assert!(factory.drives[1].closes.load(Ordering::SeqCst) > previous_closes);
    ctx.cancel();
}

#[tokio::test]
async fn reconnect_rejects_duplicate_drive_ids_and_queues_unfinished_local_repairs() {
    use crate::{ErasureSetsInit, HealSlots, new_erasure_sets};
    use s3lite_ctx::Ctx;
    use s3lite_ports::cmd::HealingTracker;
    use s3lite_types::cmd::PoolEndpoints;

    let (factory, deps, endpoints) = boot_fixture();
    deps.app.cells.rt.is_testing.store(true, Ordering::SeqCst);
    let (disks, format) = wait_for_format_erasure(&deps, &format_pool(&endpoints, true)).await.unwrap();
    let pool = PoolEndpoints { endpoints, set_count: 1, drives_per_set: 4, ..Default::default() };
    *factory.drives[1].disk_id_read_error.lock().unwrap() = Some(StorageError::UnformattedDisk);
    *factory.drives[2].disk_id_read_error.lock().unwrap() = Some(StorageError::DiskAccessDenied);
    *factory.drives[3].disk_id_read_error.lock().unwrap() = Some(StorageError::DiskNotFound);
    let init = ErasureSetsInit { endpoints: pool, storage_disks: disks, format, default_parity_count: 2, pool_index: 0 };
    let ctx = Ctx::background();
    let sets = new_erasure_sets(&ctx, init, deps.clone()).await;
    assert_eq!(sets.get_disk_map().len(), 1);

    let duplicate = factory.drives[0].files.lock().unwrap().clone();
    *factory.drives[1].files.lock().unwrap() = duplicate;
    factory.drives[2].files.lock().unwrap().clear();
    let id = sets.format.erasure.sets[0][3].clone();
    let tracker = HealingTracker { id, endpoint: factory.drives[3].endpoint.string(), finished: false, ..Default::default() };
    *factory.drives[3].tracker.lock().unwrap() = Some(tracker);
    sets.connect_disks(true).await;

    let attached = sets.get_disks(0)();
    assert_eq!(attached[0].as_ref().unwrap().endpoint(), factory.drives[0].endpoint);
    assert!(attached[1].is_none());
    assert!(attached[2].is_none());
    assert!(attached[3].is_some());
    assert_eq!(factory.drives[1].closes.load(Ordering::SeqCst), 2);
    let healing = deps.heal.background_heal_state();
    {
        let state = healing.rw_mutex.read();
        assert!(state.heal_local_disks.contains_key(&factory.drives[2].endpoint));
        assert!(state.heal_local_disks.contains_key(&factory.drives[3].endpoint));
        assert!(!state.heal_local_disks.contains_key(&factory.drives[1].endpoint));
    }
    let (other, other_deps, other_endpoints) = boot_fixture();
    wait_for_format_erasure(&other_deps, &format_pool(&other_endpoints, true)).await.unwrap();
    *factory.drives[2].files.lock().unwrap() = other.drives[2].files.lock().unwrap().clone();
    sets.connect_disks(false).await;
    assert!(sets.get_disks(0)()[2].is_none());

    sets.erasure_disks.write()[0][3] = None;
    *factory.drives[3].file_read_error.lock().unwrap() = Some(StorageError::DiskAccessDenied);
    factory.open_errors.lock().unwrap().insert(factory.drives[1].endpoint.path.clone(), StorageError::DriveIsRoot);
    sets.connect_disks(false).await;
    sets.connect_disks(true).await;
    let endpoint_errors = deps.host.options.endpoint_errors().lock();
    assert!(endpoint_errors.get(&factory.drives[3].endpoint.string()).unwrap().contains_key(&format!("Drive: {} returned {}", factory.drives[3].string(), StorageError::DiskAccessDenied)));
    ctx.cancel();
}

#[tokio::test]
async fn format_heal_declines_a_layout_different_from_the_running_pool() {
    use crate::{ErasureSetsInit, new_erasure_sets};
    use s3lite_ctx::Ctx;
    use s3lite_types::cmd::PoolEndpoints;

    let (factory, deps, endpoints) = boot_fixture();
    deps.app.cells.rt.is_testing.store(true, Ordering::SeqCst);
    let (disks, format) = wait_for_format_erasure(&deps, &format_pool(&endpoints, true)).await.unwrap();
    let pool = PoolEndpoints { endpoints, set_count: 1, drives_per_set: 4, ..Default::default() };
    let init = ErasureSetsInit { endpoints: pool, storage_disks: disks, format, default_parity_count: 2, pool_index: 0 };
    let ctx = Ctx::background();
    let sets = new_erasure_sets(&ctx, init, deps.clone()).await;

    let (foreign, foreign_deps, foreign_endpoints) = boot_fixture();
    let (_, mut foreign_format) = wait_for_format_erasure(&foreign_deps, &format_pool(&foreign_endpoints, true)).await.unwrap();
    for (disk, foreign_disk) in factory.drives[..3].iter().zip(&foreign.drives) {
        *disk.files.lock().unwrap() = foreign_disk.files.lock().unwrap().clone();
    }
    factory.drives[3].files.lock().unwrap().clear();
    let (_, error) = sets.heal_format(&ctx, false).await;
    assert!(s3lite_errkit::has(&error.unwrap(), &StorageError::CorruptedFormat));
    assert!(factory.drives[3].files.lock().unwrap().is_empty());

    // A single spare with a valid format is insufficient to discover the pool layout.
    factory.drives[0].files.lock().unwrap().clear();
    factory.drives[1].files.lock().unwrap().clear();
    let (_, error) = sets.heal_format(&ctx, false).await;
    assert!(s3lite_errkit::has(&error.unwrap(), &crate::ErasureError::ReadQuorum));

    foreign_format.format_meta_v1.version = "5".into();
    factory.drives[2].write_all(&ctx, deps.sys.meta().to_string(), "format.json".into(), s3lite_erasure::cmd::encode_format_erasure(&foreign_format)).await.unwrap();
    let (_, error) = sets.heal_format(&ctx, false).await;
    assert!(error.unwrap().to_string().contains("Unsupported version of backend format [5]"));
    let startup = wait_for_format_erasure(&deps, &format_pool(&sets.endpoints.endpoints, false)).await.err().unwrap();
    assert!(startup.to_string().contains("Unsupported version of backend format [5]"));
    ctx.cancel();
}

#[tokio::test(start_paused = true)]
async fn endpoint_monitor_reconnects_a_lost_drive_on_its_next_check() {
    use crate::{ErasureSetsInit, new_erasure_sets};
    use s3lite_ctx::Ctx;
    use s3lite_types::cmd::PoolEndpoints;
    use std::time::Duration;

    let (factory, deps, endpoints) = boot_fixture();
    deps.app.cells.rt.is_testing.store(true, Ordering::SeqCst);
    let (disks, format) = wait_for_format_erasure(&deps, &format_pool(&endpoints, true)).await.unwrap();
    let pool = PoolEndpoints { endpoints, set_count: 1, drives_per_set: 4, ..Default::default() };
    let init = ErasureSetsInit { endpoints: pool, storage_disks: disks, format, default_parity_count: 2, pool_index: 0 };
    let ctx = Ctx::background();
    let sets = new_erasure_sets(&ctx, init, deps).await;
    let monitor = tokio::spawn(sets.clone().monitor_and_connect_endpoints(ctx.clone(), Duration::from_secs(2)));
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert!(sets.last_connect_disks_op_time.lock().is_some());
    sets.erasure_disks.write()[0][1] = None;
    assert!(!sets.get_disk_map().contains_key(&factory.drives[1].endpoint));
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(sets.get_disk_map().contains_key(&factory.drives[1].endpoint));
    ctx.cancel();
    monitor.await.unwrap();

    const DEBUG_CHILD: &str = "S3LITE_SETS_MONITOR_TEST_CHILD";
    if std::env::var_os(DEBUG_CHILD).is_some() {
        assert!(*crate::SERVER_DEBUG_LOG);
    } else {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .env(DEBUG_CHILD, "1").env("_S3LITE_SERVER_DEBUG", "on")
            .args(["--exact", "prepare_storage::prepare_storage_tests::engine_port_tests::endpoint_monitor_reconnects_a_lost_drive_on_its_next_check"])
            .output().unwrap();
        assert!(output.status.success(), "{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    }
}

#[tokio::test]
async fn at_startup_an_initialized_set_can_lock_a_key_and_a_monitored_node_starts_connecting() {
    use crate::{ErasureSetsInit, new_erasure_sets};
    use s3lite_ctx::Ctx;
    use s3lite_types::cmd::PoolEndpoints;
    use std::time::Duration;

    let (_, deps, endpoints) = boot_fixture();
    let (disks, format) = wait_for_format_erasure(&deps, &format_pool(&endpoints, true)).await.unwrap();
    let pool = PoolEndpoints { endpoints, set_count: 1, drives_per_set: 4, ..Default::default() };
    let init = ErasureSetsInit { endpoints: pool, storage_disks: disks, format, default_parity_count: 2, pool_index: 0 };
    let ctx = Ctx::background();
    let sets = new_erasure_sets(&ctx, init, deps.clone()).await;
    let lock = sets.new_ns_lock("photos", "archive/scan.png");
    let hold = lock.get_lock(&ctx, &deps.operation_timeout).await.unwrap();
    lock.unlock_exclusive(hold);
    tokio::time::timeout(Duration::from_secs(2), async {
        while sets.last_connect_disks_op_time.lock().is_none() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap();
    ctx.cancel();
}

#[tokio::test]
async fn a_shared_healing_tracker_persists_resumed_progress_and_bucket_completion() {
    use crate::SharedHealingTracker;
    use s3lite_ctx::Ctx;
    use s3lite_kernel::domain::kernel::pathjoin::path_join;
    use s3lite_ports::cmd::{HEALING_TRACKER_FILENAME, HealingTracker};
    use s3lite_time::Timestamp;
    use s3lite_types::reloc::misc::BUCKET_META_PREFIX;

    let (factory, deps, endpoints) = boot_fixture();
    wait_for_format_erasure(&deps, &format_pool(&endpoints, true)).await.unwrap();
    let drive = &factory.drives[1];
    let id = drive.get_disk_id().unwrap();
    let started = Timestamp::now();
    let tracker = SharedHealingTracker::new(HealingTracker {
        disk: Some(drive.clone()),
        sys: Some(deps.sys.clone()),
        id: id.clone(),
        disk_index: 1,
        endpoint: drive.endpoint.string(),
        queued_buckets: vec!["photos".into(), "recordings".into()],
        started,
        ..Default::default()
    }, deps.app);
    assert_eq!(tracker.started(), started);
    assert_eq!(tracker.disk_index(), 1);
    assert_eq!(tracker.disk().unwrap().endpoint(), drive.endpoint);
    assert_eq!(tracker.queued_buckets(), ["photos", "recordings"]);

    tracker.set_bucket("photos");
    tracker.set_object("original.jpg");
    assert_eq!(tracker.get_bucket(), "photos");
    assert_eq!(tracker.get_object(), "original.jpg");
    tracker.update_progress(true, false, 23);
    tracker.bucket_done("photos");
    assert!(tracker.is_healed("photos"));
    tracker.set_bucket("recordings");
    tracker.update_progress(false, false, 89);
    assert_eq!(tracker.snapshot().bytes_failed, 89);
    tracker.resume();
    tracker.update(&Ctx::background()).await.unwrap();

    let path = path_join(&[BUCKET_META_PREFIX, HEALING_TRACKER_FILENAME]);
    let files = drive.files.lock().unwrap();
    let mut persisted = HealingTracker::default();
    assert!(persisted.unmarshal_msg(&files[&(deps.sys.meta().to_string(), path)]).unwrap().is_empty());
    assert_eq!(persisted.id, id);
    assert_eq!(persisted.healed_buckets, ["photos"]);
    assert_eq!(persisted.bucket, "recordings");
    assert_eq!((persisted.items_healed, persisted.bytes_done, persisted.bytes_failed), (1, 23, 0));
    assert_eq!(persisted.last_update.unix(), tracker.get_last_update().unix());
    assert_eq!(tracker.into_inner().disk_index, 1);
}

#[tokio::test]
async fn root_engine_wiring_uses_the_same_drive_settings_and_tracker_store_as_its_node() {
    use crate::{HealingTrackerPersist, RootEngineHost, RootXlStorageHost};
    use s3lite_ctx::Ctx;
    use s3lite_ports::cmd::HealingTracker;
    use s3lite_xl_storage::host::XlStorageHost;

    let (factory, deps, _) = boot_fixture();
    let app = deps.app;
    let host = RootEngineHost::of(app);
    assert_eq!(host.drive_max_timeout(), app.host_ports().drive_config.snapshot().get_max_timeout());
    assert_eq!(host.sys_dirs().meta(), deps.sys.meta());

    let dirs = super::dirs::Dirs::new("engine-rename", 1);
    let root = &dirs.paths[0];
    let xl_host = RootXlStorageHost::of(app);
    let format_error = xl_host.format_migrate(root.to_str().unwrap(), &deps.sys).unwrap_err();
    assert_eq!(format_error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
    xl_host.cleanup_tmp(root.to_str().unwrap(), &deps.sys);
    assert!(root.join(deps.sys.trash()).is_dir());
    let from = root.join("pending");
    let to = root.join("completed");
    std::fs::write(&from, b"tracked data").unwrap();
    host.rename_all(from.to_str().unwrap(), to.to_str().unwrap(), root.to_str().unwrap()).unwrap();
    assert!(!from.exists());
    assert_eq!(std::fs::read(&to).unwrap(), b"tracked data");

    let endpoint = new_endpoint(&format!("http://archive-2.invalid:9000{}", root.to_str().unwrap())).unwrap();
    let failure = host.new_storage_api(endpoint, StorageOpts::default()).err().unwrap();
    assert_eq!(failure.to_string(), "grid manager not initialized");

    let drive = &factory.drives[0];
    let mut tracker = HealingTracker { disk: Some(drive.clone()), sys: Some(deps.sys.clone()), id: "drive-a".into(), disk_index: 1, ..Default::default() };
    let (bytes, before_update) = tracker.save_prepare(app).unwrap();
    assert_eq!(bytes, before_update.encode_msg(Vec::new()));
    let ctx = Ctx::background();
    host.save_healing_tracker(&ctx, &mut tracker).await.unwrap();
    assert_eq!(drive.files.lock().unwrap().len(), 1);
    let key = drive.files.lock().unwrap().keys().next().unwrap().clone();
    let bytes = drive.read_all(&ctx, key.0, key.1).await.unwrap();
    assert_eq!(bytes, tracker.encode_msg(Vec::new()));
    tracker.update(app, &ctx).await.unwrap();
}

fn register_drives(factory: &MemoryFactory, deps: &ObjectLayerDeps) {
    use s3lite_ports::cmd::DrivePos;
    for (index, disk) in factory.drives.iter().enumerate() {
        let drive: Arc<dyn StorageAPI> = disk.clone();
        deps.drives.register(DrivePos { pool: 0, set: 0, drive: index }, &drive, false);
    }
}

#[tokio::test]
async fn local_bucket_creation_is_idempotent_only_when_forced_and_deletion_removes_the_volume() {
    use crate::{LocalPeerS3Client, Node, PeerS3Client, get_bucket_info_local, make_bucket_local};
    use s3lite_ctx::Ctx;
    use s3lite_ports::cmd::{DeleteBucketOptions, MakeBucketOptions};

    let (factory, deps, _) = boot_fixture();
    register_drives(&factory, &deps);
    let ctx = Ctx::background();
    let peer: &dyn PeerS3Client = &LocalPeerS3Client {
        node: Node::default(),
        pools: Default::default(),
        drives: deps.drives.clone(),
        sys: deps.sys.clone(),
    };
    peer.set_pools(vec![0]);
    assert_eq!(peer.get_pools(), [0]);
    peer.make_bucket(&ctx, "photos", MakeBucketOptions::default()).await.unwrap();
    let existing = make_bucket_local(&deps.drives, &ctx, "photos", MakeBucketOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&existing, &StorageError::VolumeExists));

    let forced = MakeBucketOptions { force_create: true, ..Default::default() };
    make_bucket_local(&deps.drives, &ctx, "photos", forced).await.unwrap();
    let listed = peer.list_buckets(&ctx, Default::default()).await.unwrap();
    assert_eq!(listed.iter().map(|bucket| bucket.name.as_str()).collect::<Vec<_>>(), ["photos"]);
    let info = peer.get_bucket_info(&ctx, "photos", Default::default()).await.unwrap();
    assert_eq!(info.name, "photos");

    peer.delete_bucket(&ctx, "photos", DeleteBucketOptions::default()).await.unwrap();
    let missing = get_bucket_info_local(&deps.drives, &ctx, "photos", Default::default(), &deps.sys).await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &StorageError::VolumeNotFound));
}

#[tokio::test]
async fn bucket_heal_preflight_does_not_create_missing_volumes_but_apply_restores_them() {
    use crate::{LocalPeerS3Client, Node, PeerS3Client, admin_types, heal_bucket_local};
    use s3lite_ctx::Ctx;

    let (factory, deps, _) = boot_fixture();
    register_drives(&factory, &deps);
    let ctx = Ctx::background();
    factory.drives[0].make_vol(&ctx, "photos".into()).await.unwrap();
    let preflight = admin_types::HealOpts { dry_run: true, ..Default::default() };
    assert_eq!(heal_bucket_local(&deps.drives, &ctx, "photos", preflight, &deps.sys).await.unwrap().disk_count, 4);
    assert!(factory.drives[1].stat_vol(&ctx, "photos".into()).await.is_err());

    let peer: &dyn PeerS3Client = &LocalPeerS3Client {
        node: Node::default(),
        pools: Default::default(),
        drives: deps.drives.clone(),
        sys: deps.sys.clone(),
    };
    let result = peer.heal_bucket(&ctx, "photos", Default::default()).await.unwrap();
    assert_eq!(result.before.drives.iter().filter(|drive| drive.state == admin_types::DRIVE_STATE_MISSING).count(), 3);
    assert!(result.after.drives.iter().all(|drive| drive.state == admin_types::DRIVE_STATE_OK));
    for drive in &factory.drives {
        assert!(drive.stat_vol(&ctx, "photos".into()).await.is_ok());
    }
}

#[tokio::test]
async fn bucket_listing_merges_tombstones_and_preserves_live_and_deleted_only_buckets() {
    use crate::{get_bucket_info_local, list_buckets_local};
    use s3lite_ctx::Ctx;
    use s3lite_kernel::domain::kernel::objnames::DELETED_BUCKETS_PREFIX;
    use s3lite_kernel::domain::kernel::pathjoin::path_join;
    use s3lite_time::Timestamp;
    use s3lite_types::cmd::BucketOptions;
    use s3lite_types::reloc::misc::BUCKET_META_PREFIX;

    let (factory, deps, _) = boot_fixture();
    register_drives(&factory, &deps);
    let ctx = Ctx::background();
    let deleted_at = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    for drive in &factory.drives {
        drive.make_vol(&ctx, "photos".into()).await.unwrap();
        for bucket in ["photos", "retired"] {
            let tombstone = path_join(&[deps.sys.meta(), BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX, bucket]);
            drive.volumes.lock().unwrap().insert(tombstone, deleted_at);
        }
    }
    let options = BucketOptions { deleted: true, ..Default::default() };
    let buckets = list_buckets_local(&deps.drives, &ctx, options.clone(), &deps.sys).await.unwrap();
    assert_eq!(buckets.len(), 2);
    let photos = buckets.iter().find(|bucket| bucket.name == "photos").unwrap();
    assert!(photos.created > deleted_at);
    assert_eq!(photos.deleted, deleted_at);
    let retired = get_bucket_info_local(&deps.drives, &ctx, "retired", options.clone(), &deps.sys).await.unwrap();
    assert_eq!(retired.deleted, deleted_at);
    let never_existed = get_bucket_info_local(&deps.drives, &ctx, "never-created", options, &deps.sys).await.unwrap_err();
    assert!(s3lite_errkit::has(&never_existed, &StorageError::VolumeNotFound));
}

#[tokio::test]
async fn bucket_listing_returns_an_error_when_either_of_its_source_lists_loses_quorum() {
    use crate::list_buckets_local;
    use s3lite_ctx::Ctx;
    use s3lite_types::cmd::BucketOptions;

    let (factory, deps, _) = boot_fixture();
    register_drives(&factory, &deps);
    let ctx = Ctx::background();
    let options = BucketOptions { deleted: true, ..Default::default() };
    for drive in &factory.drives {
        *drive.volume_list_error.lock().unwrap() = Some(StorageError::VolumeAccessDenied);
    }
    assert!(list_buckets_local(&deps.drives, &ctx, options.clone(), &deps.sys).await.is_err());
    for drive in &factory.drives {
        *drive.volume_list_error.lock().unwrap() = None;
        *drive.directory_list_error.lock().unwrap() = Some(StorageError::VolumeAccessDenied);
    }
    assert!(list_buckets_local(&deps.drives, &ctx, options, &deps.sys).await.is_err());
}

#[tokio::test]
async fn bucket_healing_respects_removal_policy_and_reports_a_drive_that_cannot_be_repaired() {
    use crate::{admin_types, bucket_drive_state, heal_bucket_local, look_up_bucket, make_bucket_local};
    use s3lite_ctx::Ctx;
    use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
    use s3lite_ports::cmd::MakeBucketOptions;

    let (factory, deps, _) = boot_fixture();
    register_drives(&factory, &deps);
    let ctx = Ctx::background();
    factory.drives[0].make_vol(&ctx, "photos".into()).await.unwrap();
    factory.drives[1].refuses_volume_creation.store(true, Ordering::SeqCst);
    let result = heal_bucket_local(&deps.drives, &ctx, "photos", Default::default(), &deps.sys).await.unwrap();
    let refused = result.after.drives.iter().find(|drive| drive.endpoint == factory.drives[1].endpoint.string()).unwrap();
    assert_eq!(refused.state, admin_types::DRIVE_STATE_MISSING);
    assert!(factory.drives[2].stat_vol(&ctx, "photos".into()).await.is_ok());

    let remove = admin_types::HealOpts { remove: true, ..Default::default() };
    heal_bucket_local(&deps.drives, &ctx, "photos", remove.clone(), &deps.sys).await.unwrap();
    for drive in &factory.drives {
        assert!(drive.stat_vol(&ctx, "photos".into()).await.is_err());
    }
    assert_eq!(bucket_drive_state(Some(&StorageError::DiskNotFound.into())), admin_types::DRIVE_STATE_OFFLINE);
    assert_eq!(bucket_drive_state(Some(&StorageError::DiskAccessDenied.into())), admin_types::DRIVE_STATE_CORRUPT);

    let gone = heal_bucket_local(&deps.drives, &ctx, "photos", remove.clone(), &deps.sys).await.unwrap();
    assert!(gone.after.drives.iter().all(|drive| drive.state == admin_types::DRIVE_STATE_MISSING));
    let (reserved, _) = look_up_bucket(&deps.drives.snapshot(), &ctx, SYS_RESERVED_BUCKET).await;
    assert!(reserved.iter().all(|state| *state == admin_types::DRIVE_STATE_OK));

    for drive in &factory.drives {
        drive.refuses_volume_creation.store(false, Ordering::SeqCst);
        drive.make_vol(&ctx, deps.sys.meta().to_string()).await.unwrap();
    }
    heal_bucket_local(&deps.drives, &ctx, deps.sys.meta(), remove, &deps.sys).await.unwrap();
    for drive in &factory.drives {
        assert!(drive.stat_vol(&ctx, deps.sys.meta().to_string()).await.is_ok());
        drive.refuses_volume_creation.store(true, Ordering::SeqCst);
    }
    let force = MakeBucketOptions { force_create: true, ..Default::default() };
    assert!(make_bucket_local(&deps.drives, &ctx, "unwritable", force).await.is_err());
}
