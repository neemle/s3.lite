use super::*;
use crate::scanner_buckets_tests::ScannerBuckets;
use crate::scanner_drive_tests::{TempDrive, disk_version, metadata};
use crate::scanner_metadata_tests::{ScannerMetadata, ScannerTargets, ScannerTiers};
use crate::scanner_objects_tests::ScannerObjects;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_ilm::{IlmSlots, new_expiry_state, new_lifecycle_sys_over};
use s3lite_types::cmd::{DiskInfo, XlMetaV2};
use s3lite_types::reloc::usage_cache::DataUsageEntry;
use std::sync::atomic::Ordering;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const TARGET: &str = "arn:s3lite:replication::11111111-1111-4111-8111-111111111111:archive";

fn app() -> &'static AppState {
    let app = Box::leak(Box::new(AppState::new()));
    ScannerBuckets::install(app, false, true);
    let lifecycle = new_lifecycle_sys_over(&app.buckets.bucket_metadata_sys, &app.tele, app.host_ports());
    app.ilm.set_lifecycle_sys(lifecycle.into());
    *app.buckets.bucket_metadata_sys.write() = Some(Arc::new(ScannerMetadata::default()));
    *app.tiers.tier_config_mgr.write() = Some(Arc::new(ScannerTiers(Vec::new())));
    app
}

fn object_scan(app: &'static AppState, drive: Arc<XlStorage>, versioned: bool) -> ObjectScan {
    ObjectScan {
        app, svc: ScannerService::of(app), drive, ctx: Ctx::background(),
        versioning: versioned.then(|| versioning::Versioning {
            status: versioning::ENABLED.into(), ..Default::default()
        }),
        object_lock: objectlock::Retention::default(), obj_api: Arc::new(ScannerObjects::default()),
    }
}

fn request(updates: Option<mpsc::Sender<DataUsageEntry>>) -> NsScanRequest {
    let mut cache = DataUsageCache::default();
    cache.info.name = "bucket".into();
    NsScanRequest { cache, updates, scan_mode: admin_types::HEAL_NORMAL_SCAN, we_sleep: Arc::new(|| false) }
}

fn object(path: String) -> ScannerItem {
    ScannerItem { path, bucket: "bucket".into(), prefix: "photos/doc".into(), object_name: "xl.meta".into(),
        ..Default::default() }
}

fn policy(status: &str) -> lifecycle::Lifecycle {
    let document = format!("<LifecycleConfiguration><Rule><ID>photos</ID><Status>{status}</Status>\
        <Filter><Prefix>photos/</Prefix></Filter><Expiration><Days>15</Days></Expiration>\
        </Rule></LifecycleConfiguration>");
    lifecycle::parse_lifecycle_config(document.as_bytes()).unwrap()
}

fn replication(status: &str) -> replication::Config {
    let document = format!("<ReplicationConfiguration><Role>{TARGET}</Role><Rule><ID>archive</ID>\
        <Status>{status}</Status><Priority>1</Priority><Filter><Prefix>photos/</Prefix></Filter>\
        <Destination><Bucket>{TARGET}</Bucket></Destination></Rule></ReplicationConfiguration>");
    replication::parse_config(&mut document.as_bytes()).unwrap()
}

#[tokio::test]
async fn scanner_cache_holds_only_active_lifecycle_rules_and_resolved_replication_targets() {
    let app = app();
    let ctx = Ctx::background();
    let mut cache = request(None).cache;
    attach_lifecycle(&app.ilm, &mut cache).await;
    attach_replication(&app.buckets, &app.repl, &ctx, &mut cache).await;
    assert!(cache.info.life_cycle.is_none() && cache.info.replication.config.is_none());

    *app.buckets.bucket_metadata_sys.write() = Some(Arc::new(ScannerMetadata {
        lifecycle: Some(policy("Disabled")), replication: Some(replication("Disabled")),
    }));
    attach_lifecycle(&app.ilm, &mut cache).await;
    attach_replication(&app.buckets, &app.repl, &ctx, &mut cache).await;
    assert!(cache.info.life_cycle.is_none() && cache.info.replication.config.is_none());

    *app.buckets.bucket_metadata_sys.write() = Some(Arc::new(ScannerMetadata {
        lifecycle: Some(policy("Enabled")), replication: Some(replication("Enabled")),
    }));
    attach_lifecycle(&app.ilm, &mut cache).await;
    assert!(cache.info.life_cycle.as_ref().unwrap().has_active_rules("photos/"));
    attach_replication(&app.buckets, &app.repl, &ctx, &mut cache).await;
    assert!(cache.info.replication.config.is_none());

    let target = admin_types::BucketTarget { arn: TARGET.into(), ..Default::default() };
    *app.repl.bucket_target_sys.write() = Some(Arc::new(ScannerTargets::with_targets(vec![target])));
    attach_replication(&app.buckets, &app.repl, &ctx, &mut cache).await;
    assert!(cache.info.replication.config.as_ref().unwrap().has_active_rules("photos/", true));
    assert_eq!(cache.info.replication.remotes.unwrap().targets[0].arn, TARGET);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bucket_scan_reads_metadata_and_closes_its_update_channel() {
    let app = app();
    let backend = Arc::new(ScannerObjects::default());
    *app.infra.objects.write() = Some(backend);
    let temp = TempDrive::new();
    let versions = vec![disk_version("photos/doc", 9, Timestamp::now())];
    temp.write("bucket/photos/doc/xl.meta", &metadata(versions));
    temp.write("bucket/photos/doc/part.1", b"datashard");
    app.cells.rt.is_erasure.store(true, Ordering::SeqCst);
    let (send, mut recv) = mpsc::channel(8);
    let drive = temp.drive(DiskInfo::default);
    let result = xl_storage_ns_scanner(app, &drive, &Ctx::background(), request(Some(send))).await.unwrap();
    let usage = result.size_recursive("bucket").unwrap();
    assert_eq!((usage.objects, usage.size, usage.versions), (1, 9, 1));
    assert!(result.info.updates.is_none());
    while recv.recv().await.is_some() {}
    assert_ne!(result.info.last_update, Timestamp::default());
}

#[tokio::test]
async fn bucket_scan_reports_uninitialized_storage_missing_lock_configuration_and_disk_errors() {
    let app = app();
    let temp = TempDrive::new();
    let drive = temp.drive(DiskInfo::default);
    let ctx = Ctx::background();
    let error = xl_storage_ns_scanner(app, &drive, &ctx, request(None)).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &PeerError::ServerNotInitialized));

    let backend = Arc::new(ScannerObjects::default());
    *app.infra.objects.write() = Some(backend.clone());
    ScannerBuckets::install(app, true, false);
    let error = xl_storage_ns_scanner(app, &drive, &ctx, request(None)).await.err().unwrap();
    assert_eq!(error.to_string(), "object lock configuration unavailable");

    ScannerBuckets::install(app, false, false);
    *backend.fail_disks.lock().unwrap() = true;
    let error = xl_storage_ns_scanner(app, &drive, &ctx, request(None)).await.err().unwrap();
    assert_eq!(error.to_string(), "drive listing failed");
    *backend.fail_disks.lock().unwrap() = false;
    let canceled = ctx.child();
    canceled.cancel();
    let error = xl_storage_ns_scanner(app, &drive, &canceled, request(None)).await.err().unwrap();
    assert_eq!(error.to_string(), "context canceled");
}

#[test]
fn sizing_skips_data_files_missing_metadata_and_corrupt_legacy_metadata() {
    let app = app();
    let temp = TempDrive::new();
    let scan = object_scan(app, temp.drive(DiskInfo::default), false);
    let data = temp.write("bucket/photos/doc/part.1", b"object data");
    let missing = data.replace("part.1", "xl.meta");
    let corrupt = temp.write("bucket/photos/doc/xl.json", b"{\"version\":");
    for path in [data, missing, corrupt] {
        let error = scan.size_of(object(path)).err().unwrap();
        assert!(s3lite_errkit::has(&error, &StorageError::SkipFile));
    }
}

#[test]
fn tiered_version_usage_distinguishes_archive_from_hot_storage() {
    let app = app();
    let tiers = vec![admin_types::TierConfig { name: "ARCHIVE".into(), ..Default::default() }];
    *app.tiers.tier_config_mgr.write() = Some(Arc::new(ScannerTiers(tiers)));
    let temp = TempDrive::new();
    let scan = object_scan(app, temp.drive(DiskInfo::default), true);
    let mut archived = disk_version("doc", 9, Timestamp::now());
    archived.transition_status = lifecycle::TRANSITION_COMPLETE.into();
    archived.transition_tier = "ARCHIVE".into();
    archived.transitioned_obj_name = "remote-doc".into();
    let path = temp.write("bucket/photos/doc/xl.meta", &metadata(vec![archived]));
    let summary = scan.size_of(object(path)).unwrap();
    assert_eq!(summary.tiers["ARCHIVE"].total_size, 9);
    assert_eq!(summary.tiers[storageclass::STANDARD].num_versions, 0);
    assert_eq!(summary.tiers[storageclass::RRS].num_versions, 0);
}

fn retired_version() -> FileInfoVersions {
    let mut archived = disk_version("doc", 9, Timestamp::now());
    archived.transition_status = lifecycle::TRANSITION_COMPLETE.into();
    archived.transition_tier = "ARCHIVE".into();
    archived.transitioned_obj_name = "remote-doc".into();
    archived.set_tier_free_version_id(&uuid::Uuid::new_v4().to_string());
    let mut xl = XlMetaV2::default();
    xl.add_version(archived.clone()).unwrap();
    xl.add_free_version(archived).unwrap();
    get_file_info_versions(&xl.append_to(Vec::new()).unwrap(), "bucket", "photos/doc", false).unwrap()
}

#[tokio::test]
async fn free_versions_are_queued_for_tier_cleanup_if_expiry_workers_are_configured() {
    let app = app();
    let temp = TempDrive::new();
    let scan = object_scan(app, temp.drive(DiskInfo::default), true);
    let versions = retired_version();
    assert_eq!(versions.free_versions.len(), 1);
    let item = object("unused".into());
    scan.sweep_free_versions(&versions, &item, true);
    let expiry = new_expiry_state(Ctx::background(), scan.obj_api.clone(), 0, app);
    let (sender, mut receiver) = mpsc::channel(1);
    *expiry.workers.write() = Some(Arc::new(vec![sender]));
    app.ilm.set_expiry_state(expiry);
    scan.sweep_free_versions(&versions, &item, true);
    assert!(receiver.try_recv().unwrap().is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_policy_failure_omits_the_object_contribution_but_still_emits_its_trace() {
    let app = app();
    let temp = TempDrive::new();
    let scan = object_scan(app, temp.drive(DiskInfo::default), false);
    let versions = vec![disk_version("doc", 16, Timestamp::now())];
    let path = temp.write("bucket/photos/doc/xl.meta", &metadata(versions));
    let (send, mut recv) = mpsc::channel(8);
    let done = CancellationToken::new();
    app.tele.trace.subscribe(admin_types::TRACE_SCANNER, send, done.clone(), None).unwrap();
    ScannerBuckets::install(app, true, false);
    let error = scan.size_of(object(path)).err().unwrap();
    assert!(s3lite_errkit::has(&error, &StorageError::IgnoreFileContrib));
    let trace = recv.try_recv().unwrap();
    assert!(trace.path.ends_with("bucket/photos/doc/xl.meta"));
    assert_eq!(trace.custom["size"], "0");
    done.cancel();
}
